use alloc::vec::Vec;
use core::arch::asm;
use core::ops::{Deref, DerefMut};
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use crate::memory::{FrameAllocator, MemoryMapError, PAGE_SIZE};
use crate::paging;

#[path = "address_space/self_test.rs"]
mod self_test;
#[path = "address_space/user_access.rs"]
mod user_access;

const ADDRESS_MASK: u64 = 0x000F_FFFF_FFFF_F000;
const ENTRY_PRESENT: u64 = 1;
const ENTRY_WRITABLE: u64 = 1 << 1;
const ENTRY_USER: u64 = 1 << 2;
const ENTRY_HUGE: u64 = 1 << 7;
const ENTRY_NO_EXECUTE: u64 = 1 << 63;
const INDEX_MASK: u64 = 0x1FF;
const PAGE_TABLE_CAPACITY: usize = 128;
const USER_PAGE_CAPACITY: usize = 2048;
const USER_ADDRESS_LIMIT: u64 = 0x0000_8000_0000_0000;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    AddressNotCanonical,
    AddressNotAligned,
    AlreadyMapped,
    OutOfMemory,
    PageTableCapacityExceeded,
    UserPageCapacityExceeded,
    InvalidHhdm,
    InvalidPhysicalAddress,
    InvalidPagePermissions,
    InvalidCpu,
    AlreadyActiveOnCpu,
    AddressSpaceNotActive,
    AddressSpaceActive,
    AddressSpaceDestroying,
    Paging(paging::Error),
    MemoryMap(MemoryMapError),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UserPageFlags {
    ReadOnly,
    Writable,
    Executable,
}

#[derive(Clone, Copy)]
struct UserPage {
    physical_address: u64,
}

pub struct AddressSpace {
    root_frame: u64,
    hhdm_offset: u64,
    page_tables: [u64; PAGE_TABLE_CAPACITY],
    page_table_count: usize,
    user_pages: Vec<UserPage>,
    active_cpus: AtomicU64,
    teardown_started: AtomicBool,
}

impl AddressSpace {
    pub fn new(allocator: &mut FrameAllocator<'_, '_>, hhdm_offset: u64) -> Result<Self, Error> {
        let cr4: u64;
        let cr3: u64;
        unsafe {
            asm!("mov {}, cr4", out(reg) cr4, options(nomem, nostack, preserves_flags));
            asm!("mov {}, cr3", out(reg) cr3, options(nomem, nostack, preserves_flags));
        }
        if cr4 & (1 << 12) != 0 {
            return Err(Error::Paging(paging::Error::UnsupportedPagingMode));
        }

        let mut user_pages = Vec::new();
        user_pages
            .try_reserve_exact(USER_PAGE_CAPACITY)
            .map_err(|_| Error::OutOfMemory)?;
        let root_frame = allocate_zeroed_frame(allocator, hhdm_offset)?;
        let current_root_frame = cr3 & ADDRESS_MASK;
        let current_root = match physical_to_virtual(hhdm_offset, current_root_frame) {
            Ok(address) => address as *const u64,
            Err(error) => {
                allocator
                    .release_frame(root_frame)
                    .map_err(Error::MemoryMap)?;
                return Err(error);
            }
        };
        let new_root = match physical_to_virtual(hhdm_offset, root_frame) {
            Ok(address) => address as *mut u64,
            Err(error) => {
                allocator
                    .release_frame(root_frame)
                    .map_err(Error::MemoryMap)?;
                return Err(error);
            }
        };
        unsafe {
            for index in 256..512 {
                let entry = core::ptr::read_volatile(current_root.add(index));
                core::ptr::write_volatile(new_root.add(index), entry);
            }
        }

        Ok(Self {
            root_frame,
            hhdm_offset,
            page_tables: [0; PAGE_TABLE_CAPACITY],
            page_table_count: 0,
            user_pages,
            active_cpus: AtomicU64::new(0),
            teardown_started: AtomicBool::new(false),
        })
    }

    pub fn root_frame(&self) -> u64 {
        self.root_frame
    }

    pub fn active_cpu_mask(&self) -> u64 {
        self.active_cpus.load(Ordering::Acquire)
    }

    pub fn mark_active_on_cpu(&self, cpu_index: usize) -> Result<(), Error> {
        self.try_mark_active_on_cpu(cpu_index)
            .and_then(|was_active| {
                if was_active {
                    Err(Error::AlreadyActiveOnCpu)
                } else {
                    Ok(())
                }
            })
    }

    pub fn mark_inactive_on_cpu(&self, cpu_index: usize) -> Result<(), Error> {
        let bit = cpu_bit(cpu_index)?;
        let previous = self.active_cpus.fetch_and(!bit, Ordering::AcqRel);
        if previous & bit == 0 {
            return Err(Error::AddressSpaceNotActive);
        }
        Ok(())
    }

    fn try_mark_active_on_cpu(&self, cpu_index: usize) -> Result<bool, Error> {
        if self.teardown_started.load(Ordering::Acquire) {
            return Err(Error::AddressSpaceDestroying);
        }
        let bit = cpu_bit(cpu_index)?;
        let previous = self.active_cpus.fetch_or(bit, Ordering::AcqRel);
        if self.teardown_started.load(Ordering::Acquire) {
            if previous & bit == 0 {
                self.active_cpus.fetch_and(!bit, Ordering::AcqRel);
            }
            return Err(Error::AddressSpaceDestroying);
        }
        Ok(previous & bit != 0)
    }

    pub fn activate(&mut self, cpu_index: usize) -> Result<ActiveAddressSpace<'_>, Error> {
        let interrupts_enabled = disable_interrupts();
        let previous_cr3 = read_cr3();
        let already_active = match self.try_mark_active_on_cpu(cpu_index) {
            Ok(already_active) => already_active,
            Err(error) => {
                restore_interrupts(interrupts_enabled);
                return Err(error);
            }
        };
        write_cr3(self.root_frame);
        Ok(ActiveAddressSpace {
            address_space: self,
            previous_cr3,
            interrupts_enabled,
            cpu_index,
            added_active_bit: !already_active,
        })
    }

    pub fn allocate_user_page(
        &mut self,
        allocator: &mut FrameAllocator<'_, '_>,
        virtual_address: u64,
        flags: UserPageFlags,
    ) -> Result<*mut u8, Error> {
        validate_user_address(virtual_address)?;
        if self.user_pages.len() == USER_PAGE_CAPACITY {
            return Err(Error::UserPageCapacityExceeded);
        }

        let physical_address = allocator
            .allocate_frame()
            .map_err(Error::MemoryMap)?
            .ok_or(Error::OutOfMemory)?;
        let physical_alias = match physical_to_virtual(self.hhdm_offset, physical_address) {
            Ok(address) => address as *mut u8,
            Err(error) => {
                allocator
                    .release_frame(physical_address)
                    .map_err(Error::MemoryMap)?;
                return Err(error);
            }
        };
        unsafe {
            core::ptr::write_bytes(physical_alias, 0, PAGE_SIZE as usize);
        }

        if let Err(error) = self.map_user_page(allocator, virtual_address, physical_address, flags)
        {
            allocator
                .release_frame(physical_address)
                .map_err(Error::MemoryMap)?;
            return Err(error);
        }

        self.user_pages.push(UserPage { physical_address });
        Ok(physical_alias)
    }

    fn map_user_page(
        &mut self,
        allocator: &mut FrameAllocator<'_, '_>,
        virtual_address: u64,
        physical_address: u64,
        flags: UserPageFlags,
    ) -> Result<(), Error> {
        validate_user_address(virtual_address)?;
        if physical_address & (PAGE_SIZE - 1) != 0 {
            return Err(Error::AddressNotAligned);
        }
        if physical_address & !ADDRESS_MASK != 0 {
            return Err(Error::InvalidPhysicalAddress);
        }

        let indexes = page_indexes(virtual_address);
        let mut table_frame = self.root_frame;
        let mut missing_level = None;
        for (level, index) in indexes[..3].iter().enumerate() {
            let entry = read_entry(self.hhdm_offset, table_frame, *index)?;
            if entry & ENTRY_PRESENT != 0 {
                if entry & ENTRY_HUGE != 0 {
                    return Err(Error::Paging(paging::Error::HugePageConflict));
                }
                if entry & ENTRY_USER == 0 {
                    return Err(Error::AddressNotCanonical);
                }
                table_frame = entry & ADDRESS_MASK;
            } else {
                missing_level = Some(level);
                break;
            }
        }

        if missing_level.is_none()
            && read_entry(self.hhdm_offset, table_frame, indexes[3])? & ENTRY_PRESENT != 0
        {
            return Err(Error::AlreadyMapped);
        }

        if let Some(first_missing_level) = missing_level {
            let required_tables = 3 - first_missing_level;
            if self.page_table_count + required_tables > self.page_tables.len() {
                return Err(Error::PageTableCapacityExceeded);
            }
            let mut new_tables = [0; 3];
            for index in 0..required_tables {
                match allocate_zeroed_frame(allocator, self.hhdm_offset) {
                    Ok(frame) => new_tables[index] = frame,
                    Err(error) => {
                        for frame in new_tables[..index].iter().rev() {
                            allocator.release_frame(*frame).map_err(Error::MemoryMap)?;
                        }
                        return Err(error);
                    }
                }
            }
            for level in first_missing_level..3 {
                let new_table = new_tables[level - first_missing_level];
                write_entry(
                    self.hhdm_offset,
                    table_frame,
                    indexes[level],
                    new_table | ENTRY_PRESENT | ENTRY_WRITABLE | ENTRY_USER,
                )?;
                self.page_tables[self.page_table_count] = new_table;
                self.page_table_count += 1;
                table_frame = new_table;
            }
        }

        let flags = match flags {
            UserPageFlags::ReadOnly => ENTRY_PRESENT | ENTRY_USER | ENTRY_NO_EXECUTE,
            UserPageFlags::Writable => {
                ENTRY_PRESENT | ENTRY_USER | ENTRY_WRITABLE | ENTRY_NO_EXECUTE
            }
            UserPageFlags::Executable => ENTRY_PRESENT | ENTRY_USER,
        };
        write_entry(
            self.hhdm_offset,
            table_frame,
            indexes[3],
            physical_address | flags,
        )?;
        paging::invalidate_translation(virtual_address);
        Ok(())
    }

    pub fn destroy(&mut self, allocator: &mut FrameAllocator<'_, '_>) -> Result<bool, Error> {
        if !self.teardown_started.load(Ordering::Acquire) {
            self.teardown_started.store(true, Ordering::Release);
            if self.active_cpu_mask() != 0 {
                self.teardown_started.store(false, Ordering::Release);
                return Err(Error::AddressSpaceActive);
            }
            paging::invalidate_all_translations();
            if self.active_cpu_mask() != 0 {
                self.teardown_started.store(false, Ordering::Release);
                return Err(Error::AddressSpaceActive);
            }
        } else if self.active_cpu_mask() != 0 {
            return Err(Error::AddressSpaceActive);
        }

        while let Some(page) = self.user_pages.last().copied() {
            match allocator.release_frame(page.physical_address) {
                Ok(()) => {
                    self.user_pages.pop();
                }
                Err(MemoryMapError::RecycleListFull) => return Ok(false),
                Err(error) => return Err(Error::MemoryMap(error)),
            }
        }

        while self.page_table_count > 0 {
            let index = self.page_table_count - 1;
            match allocator.release_frame(self.page_tables[index]) {
                Ok(()) => {
                    self.page_table_count = index;
                    self.page_tables[index] = 0;
                }
                Err(MemoryMapError::RecycleListFull) => return Ok(false),
                Err(error) => return Err(Error::MemoryMap(error)),
            }
        }

        if self.root_frame != 0 {
            match allocator.release_frame(self.root_frame) {
                Ok(()) => self.root_frame = 0,
                Err(MemoryMapError::RecycleListFull) => return Ok(false),
                Err(error) => return Err(Error::MemoryMap(error)),
            }
        }
        Ok(true)
    }
}

#[must_use]
pub struct ActiveAddressSpace<'space> {
    address_space: &'space mut AddressSpace,
    previous_cr3: u64,
    interrupts_enabled: bool,
    cpu_index: usize,
    added_active_bit: bool,
}

impl Deref for ActiveAddressSpace<'_> {
    type Target = AddressSpace;

    fn deref(&self) -> &Self::Target {
        self.address_space
    }
}

impl DerefMut for ActiveAddressSpace<'_> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.address_space
    }
}

impl Drop for ActiveAddressSpace<'_> {
    fn drop(&mut self) {
        write_cr3(self.previous_cr3);
        if self.added_active_bit {
            self.address_space
                .active_cpus
                .fetch_and(!(1u64 << self.cpu_index), Ordering::AcqRel);
        }
        restore_interrupts(self.interrupts_enabled);
    }
}

fn cpu_bit(cpu_index: usize) -> Result<u64, Error> {
    if cpu_index >= u64::BITS as usize {
        return Err(Error::InvalidCpu);
    }
    Ok(1u64 << cpu_index)
}

fn validate_user_address(address: u64) -> Result<(), Error> {
    if address >= USER_ADDRESS_LIMIT || !is_canonical_address(address) {
        return Err(Error::AddressNotCanonical);
    }
    if address & (PAGE_SIZE - 1) != 0 {
        return Err(Error::AddressNotAligned);
    }
    Ok(())
}

fn validate_user_range(address: u64, length: usize) -> Result<(), Error> {
    if length == 0 {
        return Ok(());
    }
    let length = u64::try_from(length).map_err(|_| Error::AddressNotCanonical)?;
    let last_address = address
        .checked_add(length - 1)
        .ok_or(Error::AddressNotCanonical)?;
    if address >= USER_ADDRESS_LIMIT
        || last_address >= USER_ADDRESS_LIMIT
        || !is_canonical_address(address)
        || !is_canonical_address(last_address)
    {
        return Err(Error::AddressNotCanonical);
    }
    Ok(())
}

fn validate_canonical_address(address: u64) -> Result<(), Error> {
    if !is_canonical_address(address) {
        return Err(Error::AddressNotCanonical);
    }
    Ok(())
}

fn is_canonical_address(address: u64) -> bool {
    let sign_extended = address >> 47;
    sign_extended == 0 || sign_extended == 0x1_FFFF
}

fn page_indexes(virtual_address: u64) -> [usize; 4] {
    [
        ((virtual_address >> 39) & INDEX_MASK) as usize,
        ((virtual_address >> 30) & INDEX_MASK) as usize,
        ((virtual_address >> 21) & INDEX_MASK) as usize,
        ((virtual_address >> 12) & INDEX_MASK) as usize,
    ]
}

fn allocate_zeroed_frame(
    allocator: &mut FrameAllocator<'_, '_>,
    hhdm_offset: u64,
) -> Result<u64, Error> {
    let frame = allocator
        .allocate_frame()
        .map_err(Error::MemoryMap)?
        .ok_or(Error::OutOfMemory)?;
    if frame == 0 || frame & (PAGE_SIZE - 1) != 0 || frame & !ADDRESS_MASK != 0 {
        allocator.release_frame(frame).map_err(Error::MemoryMap)?;
        return Err(Error::InvalidPhysicalAddress);
    }
    let address = match physical_to_virtual(hhdm_offset, frame) {
        Ok(address) => address,
        Err(error) => {
            allocator.release_frame(frame).map_err(Error::MemoryMap)?;
            return Err(error);
        }
    };
    unsafe {
        core::ptr::write_bytes(address as *mut u8, 0, PAGE_SIZE as usize);
    }
    Ok(frame)
}

fn physical_to_virtual(hhdm_offset: u64, physical_address: u64) -> Result<u64, Error> {
    let address = hhdm_offset
        .checked_add(physical_address)
        .ok_or(Error::InvalidHhdm)?;
    if !is_canonical_address(address) {
        return Err(Error::InvalidHhdm);
    }
    Ok(address)
}

fn read_entry(hhdm_offset: u64, table_frame: u64, index: usize) -> Result<u64, Error> {
    let table = physical_to_virtual(hhdm_offset, table_frame)? as *const u64;
    Ok(unsafe { core::ptr::read_volatile(table.add(index)) })
}

fn write_entry(hhdm_offset: u64, table_frame: u64, index: usize, value: u64) -> Result<(), Error> {
    let table = physical_to_virtual(hhdm_offset, table_frame)? as *mut u64;
    unsafe {
        core::ptr::write_volatile(table.add(index), value);
    }
    Ok(())
}

pub fn self_test(
    allocator: &mut FrameAllocator<'_, '_>,
    hhdm_offset: u64,
    kernel_text_address: u64,
    cpu_index: usize,
) -> Result<(), Error> {
    self_test::run(allocator, hhdm_offset, kernel_text_address, cpu_index)
}

fn read_cr3() -> u64 {
    let cr3: u64;
    unsafe {
        asm!("mov {}, cr3", out(reg) cr3, options(nomem, nostack, preserves_flags));
    }
    cr3
}

fn write_cr3(value: u64) {
    unsafe {
        asm!("mov cr3, {}", in(reg) value, options(nostack, preserves_flags));
    }
}

fn disable_interrupts() -> bool {
    let flags: u64;
    unsafe {
        asm!("pushfq", "pop {}", out(reg) flags, options(nomem, preserves_flags));
        asm!("cli", options(nomem, nostack));
    }
    flags & (1 << 9) != 0
}

fn restore_interrupts(enabled: bool) {
    if enabled {
        unsafe {
            asm!("sti", options(nomem, nostack));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{AddressSpace, Error, USER_ADDRESS_LIMIT, UserPage, validate_user_range};
    use crate::memory::{FrameAllocator, PAGE_SIZE};
    use alloc::vec;
    use alloc::vec::Vec;
    use core::sync::atomic::{AtomicBool, AtomicU64};
    use limine::memory_map::{Entry, EntryType};

    #[test]
    fn validates_user_ranges_across_page_boundaries() {
        assert_eq!(validate_user_range(0x0040_0FFF, 2), Ok(()));
    }

    #[test]
    fn rejects_user_ranges_outside_user_half_or_overflowing() {
        assert_eq!(
            validate_user_range(USER_ADDRESS_LIMIT - 4, 8),
            Err(Error::AddressNotCanonical)
        );
        assert_eq!(
            validate_user_range(u64::MAX - 1, 4),
            Err(Error::AddressNotCanonical)
        );
    }

    #[test]
    fn accepts_empty_user_ranges_without_dereferencing() {
        assert_eq!(validate_user_range(u64::MAX, 0), Ok(()));
    }

    #[test]
    fn destroy_can_resume_when_recycle_capacity_is_exhausted() {
        let map = [Entry {
            base: PAGE_SIZE,
            length: PAGE_SIZE * 4,
            entry_type: EntryType::USABLE,
        }];
        let entries = [&map[0]];
        let mut recycled = [0; 1];
        let mut allocator = FrameAllocator::new(&entries, &mut recycled);
        let root_frame = allocator.allocate_frame().unwrap().unwrap();
        let table_frame = allocator.allocate_frame().unwrap().unwrap();
        let first_page = allocator.allocate_frame().unwrap().unwrap();
        let second_page = allocator.allocate_frame().unwrap().unwrap();
        let mut address_space = AddressSpace {
            root_frame,
            hhdm_offset: 0,
            page_tables: {
                let mut frames = [0; super::PAGE_TABLE_CAPACITY];
                frames[0] = table_frame;
                frames
            },
            page_table_count: 1,
            user_pages: vec![
                UserPage {
                    physical_address: first_page,
                },
                UserPage {
                    physical_address: second_page,
                },
            ],
            active_cpus: AtomicU64::new(0),
            teardown_started: AtomicBool::new(false),
        };

        assert_eq!(address_space.destroy(&mut allocator), Ok(false));
        assert_eq!(allocator.allocate_frame(), Ok(Some(second_page)));
        assert_eq!(address_space.destroy(&mut allocator), Ok(false));
        assert_eq!(allocator.allocate_frame(), Ok(Some(first_page)));
        assert_eq!(address_space.destroy(&mut allocator), Ok(false));
        assert_eq!(allocator.allocate_frame(), Ok(Some(table_frame)));
        assert_eq!(address_space.destroy(&mut allocator), Ok(true));
        assert_eq!(allocator.allocate_frame(), Ok(Some(root_frame)));
        assert_eq!(address_space.destroy(&mut allocator), Ok(true));
    }

    #[test]
    fn destroy_rejects_an_active_address_space_until_cpu_leaves() {
        let map = [Entry {
            base: PAGE_SIZE,
            length: PAGE_SIZE * 2,
            entry_type: EntryType::USABLE,
        }];
        let entries = [&map[0]];
        let mut recycled = [0; 2];
        let mut allocator = FrameAllocator::new(&entries, &mut recycled);
        let root_frame = allocator.allocate_frame().unwrap().unwrap();
        let mut address_space = AddressSpace {
            root_frame,
            hhdm_offset: 0,
            page_tables: [0; super::PAGE_TABLE_CAPACITY],
            page_table_count: 0,
            user_pages: Vec::new(),
            active_cpus: AtomicU64::new(1),
            teardown_started: AtomicBool::new(false),
        };

        assert_eq!(
            address_space.destroy(&mut allocator),
            Err(Error::AddressSpaceActive)
        );
        assert_eq!(address_space.active_cpu_mask(), 1);
        address_space.mark_inactive_on_cpu(0).unwrap();
        assert_eq!(address_space.destroy(&mut allocator), Ok(true));
        assert_eq!(address_space.root_frame(), 0);
    }
}
