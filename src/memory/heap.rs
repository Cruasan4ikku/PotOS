use core::alloc::Layout;
use core::cell::UnsafeCell;
use core::ptr;
use core::sync::atomic::{AtomicBool, AtomicPtr, AtomicUsize, Ordering};

use crate::memory::{FrameAllocator, MemoryMapError, PAGE_SIZE};
use crate::paging::{self, PageTableManager};

#[path = "heap/backing.rs"]
mod backing;

pub use backing::map_growth;

const SLOT_SIZE: usize = 16;
const INITIAL_HEAP_SIZE: usize = 256 * 1024;
const HEAP_CAPACITY: usize = 32 * 1024 * 1024;
const HEAP_GROW_SIZE: usize = INITIAL_HEAP_SIZE;
const HEAP_CAPACITY_SLOTS: usize = HEAP_CAPACITY / SLOT_SIZE;
const HEAP_BITMAP_WORDS: usize = HEAP_CAPACITY_SLOTS.div_ceil(u64::BITS as usize);
const MAX_MAPPED_BATCH_PAGES: usize = INITIAL_HEAP_SIZE / PAGE_SIZE as usize;

pub type GrowHandler = fn(*mut u8, usize, usize) -> bool;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    AlreadyInitialized,
    InvalidBackingMemory,
    BitmapTooSmall,
    OutOfMemory,
    Paging(paging::Error),
    MemoryMap(MemoryMapError),
    RollbackFailed,
}

pub struct KernelHeap {
    start: AtomicPtr<u8>,
    size: AtomicUsize,
    capacity: AtomicUsize,
    bitmap: AtomicPtr<u64>,
    slots: AtomicUsize,
    growth: UnsafeCell<Option<GrowHandler>>,
    locked: AtomicBool,
}

// Heap metadata is protected by the atomic lock, with local interrupts disabled while held.
unsafe impl Sync for KernelHeap {}

impl KernelHeap {
    pub const fn new() -> Self {
        Self {
            start: AtomicPtr::new(ptr::null_mut()),
            size: AtomicUsize::new(0),
            capacity: AtomicUsize::new(0),
            bitmap: AtomicPtr::new(ptr::null_mut()),
            slots: AtomicUsize::new(0),
            growth: UnsafeCell::new(None),
            locked: AtomicBool::new(false),
        }
    }

    /// # Safety
    /// The memory and bitmap must remain writable and exclusively owned by this heap.
    pub unsafe fn initialize(
        &self,
        memory: *mut u8,
        size: usize,
        bitmap: *mut u64,
        bitmap_words: usize,
    ) -> Result<(), Error> {
        unsafe { self.initialize_growing(memory, size, size, bitmap, bitmap_words, None) }
    }

    /// # Safety
    /// The initial memory and bitmap must remain writable and exclusively owned.
    /// The grow handler must map each newly exposed range before returning true.
    pub unsafe fn initialize_growing(
        &self,
        memory: *mut u8,
        initial_size: usize,
        capacity: usize,
        bitmap: *mut u64,
        bitmap_words: usize,
        growth: Option<GrowHandler>,
    ) -> Result<(), Error> {
        if memory.is_null()
            || bitmap.is_null()
            || memory as usize % SLOT_SIZE != 0
            || bitmap as usize % core::mem::align_of::<u64>() != 0
            || initial_size < SLOT_SIZE
            || initial_size > capacity
            || capacity % SLOT_SIZE != 0
        {
            return Err(Error::InvalidBackingMemory);
        }

        let slots = initial_size / SLOT_SIZE;
        let capacity_slots = capacity / SLOT_SIZE;
        let required_words = capacity_slots.div_ceil(u64::BITS as usize);
        if bitmap_words < required_words {
            return Err(Error::BitmapTooSmall);
        }
        let _guard = self.lock();
        if !self.start.load(Ordering::Acquire).is_null() {
            return Err(Error::AlreadyInitialized);
        }

        unsafe {
            ptr::write_bytes(bitmap, 0, required_words);
        }
        unsafe {
            *self.growth.get() = growth;
        }
        self.size.store(initial_size, Ordering::Relaxed);
        self.capacity.store(capacity, Ordering::Relaxed);
        self.bitmap.store(bitmap, Ordering::Relaxed);
        self.slots.store(slots, Ordering::Release);
        self.start.store(memory, Ordering::Release);
        Ok(())
    }

    pub fn allocate(&self, layout: Layout) -> *mut u8 {
        let _guard = self.lock();
        let start = self.start.load(Ordering::Acquire);
        if start.is_null() {
            return ptr::null_mut();
        }

        let layout_size = layout.size().max(1);
        let required = layout_size.div_ceil(SLOT_SIZE);
        let alignment = layout.align().max(SLOT_SIZE);
        loop {
            let heap_size = self.size.load(Ordering::Relaxed);
            let slots = self.slots.load(Ordering::Relaxed);
            let bitmap = self.bitmap.load(Ordering::Relaxed);
            if let Some(offset) = find_allocation(
                start as usize,
                heap_size,
                slots,
                bitmap,
                required,
                alignment,
            ) {
                for slot in offset / SLOT_SIZE..(offset / SLOT_SIZE + required) {
                    unsafe {
                        let word = bitmap.add(slot / 64);
                        ptr::write(word, ptr::read(word) | (1u64 << (slot % 64)));
                    }
                }
                return unsafe { start.add(offset) };
            }

            let capacity = self.capacity.load(Ordering::Relaxed);
            if heap_size >= capacity {
                return ptr::null_mut();
            }
            let new_size = heap_size.saturating_add(HEAP_GROW_SIZE).min(capacity);
            let growth = unsafe { *self.growth.get() };
            let Some(growth) = growth else {
                return ptr::null_mut();
            };
            if !growth(start, heap_size, new_size) {
                return ptr::null_mut();
            }
            self.size.store(new_size, Ordering::Relaxed);
            self.slots.store(new_size / SLOT_SIZE, Ordering::Release);
        }
    }

    pub fn committed_size(&self) -> usize {
        self.size.load(Ordering::Acquire)
    }

    /// # Safety
    /// `allocation` must be a live pointer returned by this heap with `layout`.
    pub unsafe fn deallocate(&self, allocation: *mut u8, layout: Layout) {
        let _guard = self.lock();
        let start = self.start.load(Ordering::Acquire);
        assert!(!start.is_null(), "deallocating from an uninitialized heap");

        let base = start as usize;
        let address = allocation as usize;
        let offset = address
            .checked_sub(base)
            .expect("heap pointer precedes heap");
        assert!(offset % SLOT_SIZE == 0, "heap pointer is not slot aligned");

        let slots = self.slots.load(Ordering::Relaxed);
        let first_slot = offset / SLOT_SIZE;
        let count = layout.size().max(1).div_ceil(SLOT_SIZE);
        let end_slot = first_slot
            .checked_add(count)
            .expect("heap allocation range overflow");
        assert!(end_slot <= slots, "heap allocation exceeds heap bounds");

        let bitmap = self.bitmap.load(Ordering::Relaxed);
        for slot in first_slot..end_slot {
            let word = unsafe { ptr::read(bitmap.add(slot / 64)) };
            let bit = 1u64 << (slot % 64);
            assert_ne!(word & bit, 0, "heap allocation was already freed");
            unsafe {
                ptr::write(bitmap.add(slot / 64), word & !bit);
            }
        }
    }

    fn lock(&self) -> HeapLock<'_> {
        let mut interrupts_enabled = disable_interrupts();
        while self.locked.swap(true, Ordering::Acquire) {
            if interrupts_enabled {
                // Waiting CPUs must remain able to service TLB shootdown IPIs.
                enable_interrupts();
            }
            core::hint::spin_loop();
            interrupts_enabled = disable_interrupts();
        }
        HeapLock {
            locked: &self.locked,
            interrupts_enabled,
        }
    }
}

fn find_allocation(
    base: usize,
    heap_size: usize,
    slots: usize,
    bitmap: *mut u64,
    required: usize,
    alignment: usize,
) -> Option<usize> {
    let mut candidate = 0usize;
    while candidate < slots {
        let candidate_address = candidate
            .checked_mul(SLOT_SIZE)
            .and_then(|offset| base.checked_add(offset))?;
        let aligned_address = align_up(candidate_address, alignment)?;
        let aligned_offset = aligned_address.checked_sub(base)?;
        let first_slot = aligned_offset / SLOT_SIZE;
        let end_slot = first_slot.checked_add(required)?;
        if end_slot > slots || aligned_offset >= heap_size {
            return None;
        }

        let mut checked_slot = first_slot;
        let mut next_candidate = None;
        while checked_slot < end_slot {
            let word_index = checked_slot / 64;
            let bit_offset = checked_slot % 64;
            let bit_count = (64 - bit_offset).min(end_slot - checked_slot);
            let mask = if bit_count == 64 {
                u64::MAX
            } else {
                ((1u64 << bit_count) - 1) << bit_offset
            };
            let occupied = unsafe { ptr::read(bitmap.add(word_index)) } & mask;
            if occupied != 0 {
                next_candidate = Some(word_index * 64 + occupied.trailing_zeros() as usize + 1);
                break;
            }
            checked_slot += bit_count;
        }
        if let Some(slot) = next_candidate {
            candidate = slot;
            continue;
        }
        return Some(aligned_offset);
    }
    None
}

struct HeapLock<'a> {
    locked: &'a AtomicBool,
    interrupts_enabled: bool,
}

impl Drop for HeapLock<'_> {
    fn drop(&mut self) {
        self.locked.store(false, Ordering::Release);
        if self.interrupts_enabled {
            enable_interrupts();
        }
    }
}

fn align_up(value: usize, alignment: usize) -> Option<usize> {
    value
        .checked_add(alignment - 1)
        .map(|value| value & !(alignment - 1))
}

#[cfg(target_os = "none")]
fn disable_interrupts() -> bool {
    use core::arch::asm;

    let flags: u64;
    unsafe {
        asm!("pushfq", "pop {}", out(reg) flags);
        asm!("cli", options(nomem, nostack));
    }
    flags & (1 << 9) != 0
}

#[cfg(not(target_os = "none"))]
fn disable_interrupts() -> bool {
    false
}

#[cfg(target_os = "none")]
fn enable_interrupts() {
    use core::arch::asm;

    unsafe {
        asm!("sti", options(nomem, nostack));
    }
}

#[cfg(not(target_os = "none"))]
fn enable_interrupts() {}

pub static KERNEL_HEAP: KernelHeap = KernelHeap::new();

static mut HEAP_BITMAP: [u64; HEAP_BITMAP_WORDS] = [0; HEAP_BITMAP_WORDS];

pub fn initialize(
    allocator: &mut FrameAllocator<'static, 'static>,
    hhdm_offset: u64,
    growth: GrowHandler,
) -> Result<(), Error> {
    let mut manager = PageTableManager::new(allocator, hhdm_offset).map_err(Error::Paging)?;
    let base = manager
        .find_free_virtual_range(HEAP_CAPACITY / PAGE_SIZE as usize)
        .map_err(Error::Paging)?;
    backing::map_heap_pages(&mut manager, base, 0, INITIAL_HEAP_SIZE)?;
    unsafe {
        let bitmap = core::ptr::addr_of_mut!(HEAP_BITMAP).cast::<u64>();
        KERNEL_HEAP.initialize_growing(
            base as *mut u8,
            INITIAL_HEAP_SIZE,
            HEAP_CAPACITY,
            bitmap,
            HEAP_BITMAP_WORDS,
            Some(growth),
        )
    }
}

pub fn self_test() -> Result<(), Error> {
    let first_layout = Layout::from_size_align(33, 64).expect("constant heap test layout");
    let second_layout = Layout::from_size_align(128, 16).expect("constant heap test layout");
    let first = KERNEL_HEAP.allocate(first_layout);
    if first.is_null() {
        return Err(Error::OutOfMemory);
    }
    let second = KERNEL_HEAP.allocate(second_layout);
    if second.is_null() {
        unsafe {
            KERNEL_HEAP.deallocate(first, first_layout);
        }
        return Err(Error::OutOfMemory);
    }
    if first as usize % 64 != 0 || (second as usize) < first as usize + first_layout.size() {
        unsafe {
            KERNEL_HEAP.deallocate(second, second_layout);
            KERNEL_HEAP.deallocate(first, first_layout);
        }
        return Err(Error::InvalidBackingMemory);
    }

    unsafe {
        KERNEL_HEAP.deallocate(second, second_layout);
        KERNEL_HEAP.deallocate(first, first_layout);
    }
    let reused = KERNEL_HEAP.allocate(first_layout);
    if reused != first {
        if !reused.is_null() {
            unsafe {
                KERNEL_HEAP.deallocate(reused, first_layout);
            }
        }
        return Err(Error::InvalidBackingMemory);
    }
    unsafe {
        KERNEL_HEAP.deallocate(reused, first_layout);
    }

    let growth_layout = Layout::from_size_align(INITIAL_HEAP_SIZE + SLOT_SIZE, SLOT_SIZE)
        .expect("constant heap growth test layout");
    let growth_allocation = KERNEL_HEAP.allocate(growth_layout);
    if growth_allocation.is_null() {
        return Err(Error::OutOfMemory);
    }
    unsafe {
        ptr::write_volatile(growth_allocation, 0xA5);
        ptr::write_volatile(growth_allocation.add(growth_layout.size() - 1), 0x5A);
        if ptr::read_volatile(growth_allocation) != 0xA5
            || ptr::read_volatile(growth_allocation.add(growth_layout.size() - 1)) != 0x5A
        {
            KERNEL_HEAP.deallocate(growth_allocation, growth_layout);
            return Err(Error::InvalidBackingMemory);
        }
        KERNEL_HEAP.deallocate(growth_allocation, growth_layout);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[repr(align(4096))]
    struct TestMemory([u8; 4096]);

    #[repr(align(4096))]
    struct GrowTestMemory([u8; 8192]);

    fn allow_test_growth(_base: *mut u8, old_size: usize, new_size: usize) -> bool {
        new_size > old_size
    }

    #[test]
    fn heap_honors_alignment_and_reuses_freed_slots() {
        let mut memory = TestMemory([0; 4096]);
        let mut bitmap = [0u64; 4];
        let heap = KernelHeap::new();
        unsafe {
            heap.initialize(
                memory.0.as_mut_ptr(),
                memory.0.len(),
                bitmap.as_mut_ptr(),
                bitmap.len(),
            )
            .unwrap();
        }

        let layout = Layout::from_size_align(33, 64).unwrap();
        let first = heap.allocate(layout);
        let second = heap.allocate(Layout::from_size_align(100, 16).unwrap());
        assert!(!first.is_null());
        assert_eq!(first as usize % 64, 0);
        assert!(!second.is_null());
        assert!(second as usize >= first as usize + layout.size());

        unsafe {
            heap.deallocate(first, layout);
        }
        assert_eq!(heap.allocate(layout), first);
    }

    #[test]
    fn heap_reports_exhaustion_without_overlapping_allocations() {
        let mut memory = TestMemory([0; 4096]);
        let mut bitmap = [0u64; 4];
        let heap = KernelHeap::new();
        unsafe {
            heap.initialize(
                memory.0.as_mut_ptr(),
                memory.0.len(),
                bitmap.as_mut_ptr(),
                bitmap.len(),
            )
            .unwrap();
        }

        let layout = Layout::from_size_align(2048, 16).unwrap();
        let first = heap.allocate(layout);
        let second = heap.allocate(layout);
        let exhausted = heap.allocate(Layout::from_size_align(16, 16).unwrap());
        assert!(!first.is_null());
        assert!(!second.is_null());
        assert!(exhausted.is_null());
    }

    #[test]
    fn heap_grows_only_after_committed_slots_are_full() {
        let mut memory = GrowTestMemory([0; 8192]);
        let mut bitmap = [0u64; 8];
        let heap = KernelHeap::new();
        unsafe {
            heap.initialize_growing(
                memory.0.as_mut_ptr(),
                4096,
                memory.0.len(),
                bitmap.as_mut_ptr(),
                bitmap.len(),
                Some(allow_test_growth),
            )
            .unwrap();
        }

        let first = heap.allocate(Layout::from_size_align(4096, 16).unwrap());
        assert_eq!(heap.committed_size(), 4096);
        let second = heap.allocate(Layout::from_size_align(16, 16).unwrap());
        assert!(!first.is_null());
        assert!(!second.is_null());
        assert!(second as usize >= memory.0.as_ptr() as usize + 4096);
        assert_eq!(heap.committed_size(), 8192);
    }

    #[test]
    fn heap_rejects_reinitialization_and_undersized_bitmap() {
        let mut memory = TestMemory([0; 4096]);
        let mut bitmap = [0u64; 4];
        let heap = KernelHeap::new();
        unsafe {
            heap.initialize(
                memory.0.as_mut_ptr(),
                memory.0.len(),
                bitmap.as_mut_ptr(),
                bitmap.len(),
            )
            .unwrap();
            assert_eq!(
                heap.initialize(
                    memory.0.as_mut_ptr(),
                    memory.0.len(),
                    bitmap.as_mut_ptr(),
                    bitmap.len(),
                ),
                Err(Error::AlreadyInitialized)
            );
        }

        let another_heap = KernelHeap::new();
        unsafe {
            assert_eq!(
                another_heap.initialize(
                    memory.0.as_mut_ptr(),
                    memory.0.len(),
                    bitmap.as_mut_ptr(),
                    1,
                ),
                Err(Error::BitmapTooSmall)
            );
        }
    }
}
