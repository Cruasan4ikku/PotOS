use core::cell::UnsafeCell;
use core::mem::MaybeUninit;
use core::sync::atomic::{AtomicBool, Ordering};

use limine::memory_map::{Entry, EntryType};

pub const PAGE_SIZE: u64 = 4096;
const RECYCLED_FRAME_CAPACITY: usize = 4096;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MemoryMapError {
    AddressOverflow,
    DoubleFree,
    FrameNotAllocated,
    InvalidFrame,
    RecycleListFull,
    RegionCountOverflow,
    UsableMemoryOverflow,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GlobalFrameAllocatorError {
    AlreadyInitialized,
    NotInitialized,
    MemoryMap(MemoryMapError),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MemorySummary {
    pub usable_regions: usize,
    pub allocatable_bytes: u64,
}

pub fn summarize(entries: &[&Entry]) -> Result<MemorySummary, MemoryMapError> {
    let mut summary = MemorySummary {
        usable_regions: 0,
        allocatable_bytes: 0,
    };

    for entry in entries {
        if entry.entry_type != EntryType::USABLE {
            continue;
        }

        if let Some((start, end)) = aligned_bounds(entry.base, entry.length)? {
            summary.usable_regions = summary
                .usable_regions
                .checked_add(1)
                .ok_or(MemoryMapError::RegionCountOverflow)?;
            summary.allocatable_bytes = summary
                .allocatable_bytes
                .checked_add(end - start)
                .ok_or(MemoryMapError::UsableMemoryOverflow)?;
        }
    }

    Ok(summary)
}

pub fn physical_address_limit(entries: &[&Entry]) -> Result<u64, MemoryMapError> {
    let mut limit = 0;
    for entry in entries {
        let end = entry
            .base
            .checked_add(entry.length)
            .ok_or(MemoryMapError::AddressOverflow)?;
        limit = limit.max(end);
    }
    Ok(limit)
}

pub struct FrameAllocator<'entries, 'recycled> {
    entries: &'entries [&'entries Entry],
    recycled: &'recycled mut [u64],
    recycled_len: usize,
    next_entry: usize,
    next_frame: u64,
    region_end: u64,
    current_entry: Option<usize>,
    current_start: u64,
}

struct GlobalFrameAllocator {
    initialized: AtomicBool,
    locked: AtomicBool,
    allocator: UnsafeCell<MaybeUninit<FrameAllocator<'static, 'static>>>,
}

// The atomic lock serializes allocator access across CPUs and disables local interrupts.
unsafe impl Sync for GlobalFrameAllocator {}

impl GlobalFrameAllocator {
    const fn new() -> Self {
        Self {
            initialized: AtomicBool::new(false),
            locked: AtomicBool::new(false),
            allocator: UnsafeCell::new(MaybeUninit::uninit()),
        }
    }
}

static GLOBAL_FRAME_ALLOCATOR: GlobalFrameAllocator = GlobalFrameAllocator::new();
static mut RECYCLED_FRAMES: [u64; RECYCLED_FRAME_CAPACITY] = [0; RECYCLED_FRAME_CAPACITY];

pub fn initialize_global(
    entries: &'static [&'static Entry],
) -> Result<(), GlobalFrameAllocatorError> {
    let _guard = GlobalFrameLock::acquire();
    if GLOBAL_FRAME_ALLOCATOR.initialized.load(Ordering::Acquire) {
        return Err(GlobalFrameAllocatorError::AlreadyInitialized);
    }

    let recycled_pointer = core::ptr::addr_of_mut!(RECYCLED_FRAMES).cast::<u64>();
    let recycled: &'static mut [u64] =
        unsafe { core::slice::from_raw_parts_mut(recycled_pointer, RECYCLED_FRAME_CAPACITY) };
    unsafe {
        (*GLOBAL_FRAME_ALLOCATOR.allocator.get()).write(FrameAllocator::new(entries, recycled));
    }
    GLOBAL_FRAME_ALLOCATOR
        .initialized
        .store(true, Ordering::Release);
    Ok(())
}

pub fn with_global_allocator<R>(
    operation: impl FnOnce(&mut FrameAllocator<'static, 'static>) -> R,
) -> Result<R, GlobalFrameAllocatorError> {
    let _guard = GlobalFrameLock::acquire();
    if !GLOBAL_FRAME_ALLOCATOR.initialized.load(Ordering::Acquire) {
        return Err(GlobalFrameAllocatorError::NotInitialized);
    }

    let allocator = unsafe { (&mut *GLOBAL_FRAME_ALLOCATOR.allocator.get()).assume_init_mut() };
    Ok(operation(allocator))
}

pub fn available_bytes() -> Result<u64, GlobalFrameAllocatorError> {
    with_global_allocator(|allocator| allocator.available_bytes())?
        .map_err(GlobalFrameAllocatorError::MemoryMap)
}

struct GlobalFrameLock {
    interrupts_enabled: bool,
}

impl GlobalFrameLock {
    fn acquire() -> Self {
        let mut interrupts_enabled = disable_interrupts();
        while GLOBAL_FRAME_ALLOCATOR.locked.swap(true, Ordering::Acquire) {
            // A lock waiter must be able to acknowledge synchronous TLB IPIs.
            restore_interrupts(interrupts_enabled);
            core::hint::spin_loop();
            interrupts_enabled = disable_interrupts();
        }
        Self { interrupts_enabled }
    }
}

impl Drop for GlobalFrameLock {
    fn drop(&mut self) {
        GLOBAL_FRAME_ALLOCATOR
            .locked
            .store(false, Ordering::Release);
        restore_interrupts(self.interrupts_enabled);
    }
}

impl<'entries, 'recycled> FrameAllocator<'entries, 'recycled> {
    pub const fn new(entries: &'entries [&'entries Entry], recycled: &'recycled mut [u64]) -> Self {
        Self {
            entries,
            recycled,
            recycled_len: 0,
            next_entry: 0,
            next_frame: 0,
            region_end: 0,
            current_entry: None,
            current_start: 0,
        }
    }

    pub fn allocate_frame(&mut self) -> Result<Option<u64>, MemoryMapError> {
        if self.recycled_len > 0 {
            self.recycled_len -= 1;
            return Ok(Some(self.recycled[self.recycled_len]));
        }

        loop {
            if self.next_frame < self.region_end {
                let frame = self.next_frame;
                self.next_frame = self
                    .next_frame
                    .checked_add(PAGE_SIZE)
                    .ok_or(MemoryMapError::AddressOverflow)?;
                return Ok(Some(frame));
            }

            let Some(entry) = self.entries.get(self.next_entry) else {
                return Ok(None);
            };
            self.next_entry += 1;

            if entry.entry_type != EntryType::USABLE {
                continue;
            }

            if let Some((start, end)) = aligned_bounds(entry.base, entry.length)? {
                self.current_entry = Some(self.next_entry - 1);
                self.current_start = start;
                self.next_frame = start;
                self.region_end = end;
            }
        }
    }

    pub fn available_bytes(&self) -> Result<u64, MemoryMapError> {
        let mut available_frames = self.recycled_len as u64;
        if self.next_frame < self.region_end {
            available_frames = available_frames
                .checked_add((self.region_end - self.next_frame) / PAGE_SIZE)
                .ok_or(MemoryMapError::UsableMemoryOverflow)?;
        }

        for entry in self.entries.iter().skip(self.next_entry) {
            if entry.entry_type != EntryType::USABLE {
                continue;
            }
            if let Some((start, end)) = aligned_bounds(entry.base, entry.length)? {
                available_frames = available_frames
                    .checked_add((end - start) / PAGE_SIZE)
                    .ok_or(MemoryMapError::UsableMemoryOverflow)?;
            }
        }

        available_frames
            .checked_mul(PAGE_SIZE)
            .ok_or(MemoryMapError::UsableMemoryOverflow)
    }

    pub fn release_frame(&mut self, frame: u64) -> Result<(), MemoryMapError> {
        self.release_frames(&[frame])
    }

    pub fn release_frames(&mut self, frames: &[u64]) -> Result<(), MemoryMapError> {
        let new_len = self.release_length(frames)?;
        self.recycled[self.recycled_len..new_len].copy_from_slice(frames);
        self.recycled_len = new_len;
        Ok(())
    }

    pub fn validate_release_frames(&self, frames: &[u64]) -> Result<(), MemoryMapError> {
        self.release_length(frames).map(|_| ())
    }

    fn release_length(&self, frames: &[u64]) -> Result<usize, MemoryMapError> {
        for (index, frame) in frames.iter().copied().enumerate() {
            if self.recycled[..self.recycled_len].contains(&frame)
                || frames[..index].contains(&frame)
            {
                return Err(MemoryMapError::DoubleFree);
            }
            self.allocated_frame(frame)?;
        }

        self.recycled_len
            .checked_add(frames.len())
            .filter(|length| *length <= self.recycled.len())
            .ok_or(MemoryMapError::RecycleListFull)
    }

    fn allocated_frame(&self, frame: u64) -> Result<(), MemoryMapError> {
        if frame == 0 || frame & (PAGE_SIZE - 1) != 0 {
            return Err(MemoryMapError::InvalidFrame);
        }

        let mut containing_entry = None;
        for (index, entry) in self.entries.iter().enumerate() {
            if entry.entry_type != EntryType::USABLE {
                continue;
            }
            if let Some((start, end)) = aligned_bounds(entry.base, entry.length)? {
                if frame >= start && frame < end {
                    containing_entry = Some(index);
                    break;
                }
            }
        }
        let Some(entry_index) = containing_entry else {
            return Err(MemoryMapError::InvalidFrame);
        };
        let Some(current_entry) = self.current_entry else {
            return Err(MemoryMapError::FrameNotAllocated);
        };
        let was_allocated = entry_index < current_entry
            || (entry_index == current_entry
                && frame >= self.current_start
                && frame < self.next_frame);
        if !was_allocated {
            return Err(MemoryMapError::FrameNotAllocated);
        }
        Ok(())
    }
}

#[cfg(target_os = "none")]
fn disable_interrupts() -> bool {
    use core::arch::asm;

    let flags: u64;
    unsafe {
        asm!("pushfq", "pop {}", out(reg) flags, options(nomem, preserves_flags));
        asm!("cli", options(nomem, nostack));
    }
    flags & (1 << 9) != 0
}

#[cfg(not(target_os = "none"))]
fn disable_interrupts() -> bool {
    false
}

#[cfg(target_os = "none")]
fn restore_interrupts(enabled: bool) {
    if enabled {
        unsafe {
            core::arch::asm!("sti", options(nomem, nostack));
        }
    }
}

#[cfg(not(target_os = "none"))]
fn restore_interrupts(_enabled: bool) {}

fn aligned_bounds(base: u64, length: u64) -> Result<Option<(u64, u64)>, MemoryMapError> {
    let end = base
        .checked_add(length)
        .ok_or(MemoryMapError::AddressOverflow)?;
    let start = base
        .checked_add(PAGE_SIZE - 1)
        .ok_or(MemoryMapError::AddressOverflow)?
        & !(PAGE_SIZE - 1);
    let start = start.max(PAGE_SIZE);
    let end = end & !(PAGE_SIZE - 1);

    if start >= end {
        Ok(None)
    } else {
        Ok(Some((start, end)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(base: u64, length: u64, entry_type: EntryType) -> Entry {
        Entry {
            base,
            length,
            entry_type,
        }
    }

    #[test]
    fn allocator_aligns_ranges_and_exhausts_them() {
        let map = [entry(0x1003, 0x6000, EntryType::USABLE)];
        let entries = [&map[0]];
        let mut recycled = [];
        let mut allocator = FrameAllocator::new(&entries, &mut recycled);

        assert_eq!(allocator.allocate_frame(), Ok(Some(0x2000)));
        assert_eq!(allocator.allocate_frame(), Ok(Some(0x3000)));
        assert_eq!(allocator.allocate_frame(), Ok(Some(0x4000)));
        assert_eq!(allocator.allocate_frame(), Ok(Some(0x5000)));
        assert_eq!(allocator.allocate_frame(), Ok(Some(0x6000)));
        assert_eq!(allocator.allocate_frame(), Ok(None));
    }

    #[test]
    fn available_bytes_tracks_allocated_and_recycled_frames() {
        let map = [
            entry(0x1000, 0x3000, EntryType::USABLE),
            entry(0x4000, 0x1000, EntryType::RESERVED),
            entry(0x5000, 0x2000, EntryType::USABLE),
        ];
        let entries = [&map[0], &map[1], &map[2]];
        let mut recycled = [0; 1];
        let mut allocator = FrameAllocator::new(&entries, &mut recycled);

        assert_eq!(allocator.available_bytes(), Ok(5 * PAGE_SIZE));
        let frame = allocator.allocate_frame().unwrap().unwrap();
        assert_eq!(allocator.available_bytes(), Ok(4 * PAGE_SIZE));
        allocator.release_frame(frame).unwrap();
        assert_eq!(allocator.available_bytes(), Ok(5 * PAGE_SIZE));
        assert_eq!(allocator.allocate_frame(), Ok(Some(frame)));
        assert_eq!(allocator.available_bytes(), Ok(4 * PAGE_SIZE));
    }

    #[test]
    fn allocator_skips_reserved_regions() {
        let map = [
            entry(0x1000, 0x2000, EntryType::USABLE),
            entry(0x3000, 0x1000, EntryType::RESERVED),
            entry(0x4000, 0x1000, EntryType::USABLE),
        ];
        let entries = [&map[0], &map[1], &map[2]];
        let mut recycled = [];
        let mut allocator = FrameAllocator::new(&entries, &mut recycled);

        assert_eq!(allocator.allocate_frame(), Ok(Some(0x1000)));
        assert_eq!(allocator.allocate_frame(), Ok(Some(0x2000)));
        assert_eq!(allocator.allocate_frame(), Ok(Some(0x4000)));
        assert_eq!(allocator.allocate_frame(), Ok(None));
    }

    #[test]
    fn allocator_never_returns_the_zero_page() {
        let map = [entry(0, 0x3000, EntryType::USABLE)];
        let entries = [&map[0]];
        let mut recycled = [];
        let mut allocator = FrameAllocator::new(&entries, &mut recycled);

        assert_eq!(allocator.allocate_frame(), Ok(Some(PAGE_SIZE)));
    }

    #[test]
    fn allocator_rejects_overflowing_regions() {
        let map = [entry(
            u64::MAX - (PAGE_SIZE - 1),
            PAGE_SIZE,
            EntryType::USABLE,
        )];
        let entries = [&map[0]];
        let mut recycled = [];
        let mut allocator = FrameAllocator::new(&entries, &mut recycled);

        assert_eq!(
            allocator.allocate_frame(),
            Err(MemoryMapError::AddressOverflow)
        );
    }

    #[test]
    fn summary_counts_only_allocatable_pages() {
        let map = [
            entry(0x1003, 0x5000, EntryType::USABLE),
            entry(0x7000, 0x4000, EntryType::RESERVED),
            entry(0xA000, 0x3000, EntryType::USABLE),
        ];
        let entries = [&map[0], &map[1], &map[2]];

        assert_eq!(
            summarize(&entries),
            Ok(MemorySummary {
                usable_regions: 2,
                allocatable_bytes: 7 * PAGE_SIZE,
            })
        );
    }

    #[test]
    fn physical_address_limit_covers_all_memory_map_entries() {
        let map = [
            entry(0x1000, 0x3000, EntryType::USABLE),
            entry(0x8000, 0x5000, EntryType::RESERVED),
        ];
        let entries = [&map[0], &map[1]];

        assert_eq!(physical_address_limit(&entries), Ok(0xD000));
    }

    #[test]
    fn physical_address_limit_rejects_overflow() {
        let map = [entry(u64::MAX - 0xFFF, 0x2000, EntryType::RESERVED)];
        let entries = [&map[0]];

        assert_eq!(
            physical_address_limit(&entries),
            Err(MemoryMapError::AddressOverflow)
        );
    }

    #[test]
    fn allocator_reuses_released_frames() {
        let map = [entry(0x1000, 0x3000, EntryType::USABLE)];
        let entries = [&map[0]];
        let mut recycled = [0; 2];
        let mut allocator = FrameAllocator::new(&entries, &mut recycled);

        assert_eq!(allocator.allocate_frame(), Ok(Some(0x1000)));
        assert_eq!(allocator.allocate_frame(), Ok(Some(0x2000)));
        assert_eq!(allocator.release_frame(0x1000), Ok(()));
        assert_eq!(allocator.allocate_frame(), Ok(Some(0x1000)));
    }

    #[test]
    fn allocator_rejects_invalid_unallocated_and_duplicate_releases() {
        let map = [entry(0x1000, 0x3000, EntryType::USABLE)];
        let entries = [&map[0]];
        let mut recycled = [0; 2];
        let mut allocator = FrameAllocator::new(&entries, &mut recycled);

        assert_eq!(
            allocator.release_frame(0),
            Err(MemoryMapError::InvalidFrame)
        );
        assert_eq!(
            allocator.release_frame(0x2000),
            Err(MemoryMapError::FrameNotAllocated)
        );
        assert_eq!(allocator.allocate_frame(), Ok(Some(0x1000)));
        assert_eq!(allocator.release_frame(0x1000), Ok(()));
        assert_eq!(
            allocator.release_frame(0x1000),
            Err(MemoryMapError::DoubleFree)
        );
    }

    #[test]
    fn allocator_reports_recycle_capacity_without_losing_frame() {
        let map = [entry(0x1000, 0x3000, EntryType::USABLE)];
        let entries = [&map[0]];
        let mut recycled = [0; 1];
        let mut allocator = FrameAllocator::new(&entries, &mut recycled);

        assert_eq!(allocator.allocate_frame(), Ok(Some(0x1000)));
        assert_eq!(allocator.allocate_frame(), Ok(Some(0x2000)));
        assert_eq!(allocator.release_frame(0x1000), Ok(()));
        assert_eq!(
            allocator.release_frame(0x2000),
            Err(MemoryMapError::RecycleListFull)
        );
        assert_eq!(allocator.allocate_frame(), Ok(Some(0x1000)));
    }

    #[test]
    fn allocator_reuses_successfully_released_frame_batches() {
        let map = [entry(0x1000, 0x2000, EntryType::USABLE)];
        let entries = [&map[0]];
        let mut recycled = [0; 2];
        let mut allocator = FrameAllocator::new(&entries, &mut recycled);

        assert_eq!(allocator.allocate_frame(), Ok(Some(0x1000)));
        assert_eq!(allocator.allocate_frame(), Ok(Some(0x2000)));
        assert_eq!(allocator.release_frames(&[0x1000, 0x2000]), Ok(()));
        assert_eq!(allocator.allocate_frame(), Ok(Some(0x2000)));
        assert_eq!(allocator.allocate_frame(), Ok(Some(0x1000)));
    }

    #[test]
    fn allocator_releases_frame_batches_atomically() {
        let map = [entry(0x1000, 0x4000, EntryType::USABLE)];
        let entries = [&map[0]];
        let mut recycled = [0; 2];
        let mut allocator = FrameAllocator::new(&entries, &mut recycled);

        assert_eq!(allocator.allocate_frame(), Ok(Some(0x1000)));
        assert_eq!(allocator.allocate_frame(), Ok(Some(0x2000)));
        assert_eq!(allocator.allocate_frame(), Ok(Some(0x3000)));
        assert_eq!(
            allocator.release_frames(&[0x1000, 0x5000]),
            Err(MemoryMapError::InvalidFrame)
        );
        assert_eq!(allocator.allocate_frame(), Ok(Some(0x4000)));
        assert_eq!(allocator.allocate_frame(), Ok(None));
    }

    #[test]
    fn allocator_batch_capacity_failure_does_not_release_any_frames() {
        let map = [entry(0x1000, 0x4000, EntryType::USABLE)];
        let entries = [&map[0]];
        let mut recycled = [0; 1];
        let mut allocator = FrameAllocator::new(&entries, &mut recycled);

        assert_eq!(allocator.allocate_frame(), Ok(Some(0x1000)));
        assert_eq!(allocator.allocate_frame(), Ok(Some(0x2000)));
        assert_eq!(allocator.allocate_frame(), Ok(Some(0x3000)));
        assert_eq!(
            allocator.release_frames(&[0x1000, 0x2000]),
            Err(MemoryMapError::RecycleListFull)
        );
        assert_eq!(allocator.allocate_frame(), Ok(Some(0x4000)));
        assert_eq!(allocator.allocate_frame(), Ok(None));
    }

    #[test]
    fn allocator_stress_cycles_recycled_frames_without_duplicates() {
        const FRAME_COUNT: usize = 128;
        let map = [entry(
            PAGE_SIZE,
            FRAME_COUNT as u64 * PAGE_SIZE,
            EntryType::USABLE,
        )];
        let entries = [&map[0]];
        let mut recycled = [0; FRAME_COUNT];
        let mut allocator = FrameAllocator::new(&entries, &mut recycled);
        let mut frames = [0; FRAME_COUNT];

        for frame in &mut frames {
            *frame = allocator.allocate_frame().unwrap().unwrap();
        }
        for index in 0..FRAME_COUNT {
            assert_eq!(frames[index], PAGE_SIZE * (index as u64 + 1));
        }
        for frame in &frames {
            allocator.release_frame(*frame).unwrap();
        }
        for frame in frames.iter().rev() {
            assert_eq!(allocator.allocate_frame(), Ok(Some(*frame)));
        }
        assert_eq!(allocator.allocate_frame(), Ok(None));
    }
}
