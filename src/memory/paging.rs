use core::arch::asm;

use crate::memory::{FrameAllocator, MemoryMapError, PAGE_SIZE};

const ENTRY_PRESENT: u64 = 1;
const ENTRY_WRITABLE: u64 = 1 << 1;
const ENTRY_USER: u64 = 1 << 2;
const ENTRY_WRITE_THROUGH: u64 = 1 << 3;
const ENTRY_CACHE_DISABLE: u64 = 1 << 4;
const ENTRY_HUGE: u64 = 1 << 7;
const ENTRY_NO_EXECUTE: u64 = 1 << 63;
const ADDRESS_MASK: u64 = 0x000F_FFFF_FFFF_F000;
const INDEX_MASK: u64 = 0x1FF;
const EFER_MSR: u32 = 0xC000_0080;
const EFER_NXE: u64 = 1 << 11;
const CR0_WRITE_PROTECT: u64 = 1 << 16;
const OWNED_TABLE_CAPACITY: usize = 128;
#[path = "paging/mapping.rs"]
mod mapping;
#[path = "paging/protection.rs"]
mod protection;
#[path = "paging/stacks.rs"]
mod stacks;
#[path = "paging/tlb.rs"]
mod tlb;

pub use stacks::{map_kernel_bootstrap_stack, map_kernel_stack};
use tlb::flush_translation;
pub use tlb::{
    invalidate_all_translations, invalidate_local_all, invalidate_local_translation,
    invalidate_translation, set_tlb_shootdown_handler,
};

const TEST_VIRTUAL_ADDRESSES: [u64; 8] = [
    0xFFFF_FF00_0000_0000,
    0xFFFF_FE80_0000_0000,
    0xFFFF_FD00_0000_0000,
    0xFFFF_FC00_0000_0000,
    0xFFFF_FB00_0000_0000,
    0xFFFF_FA00_0000_0000,
    0xFFFF_F900_0000_0000,
    0xFFFF_F800_0000_0000,
];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PageFlags {
    ReadOnly,
    Writable,
    ReadOnlyExecutable,
    Device,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    AddressNotCanonical,
    AddressNotAligned,
    AlreadyMapped,
    PhysicalAddressOutOfRange,
    OutOfMemory,
    FrameReuseFailed,
    NxUnsupported,
    ProtectionSetupFailed,
    OwnedTableCapacityExceeded,
    PageTablesNotReclaimed,
    UnsupportedPagingMode,
    InvalidHhdm,
    NoFreeVirtualAddress,
    HugePageConflict,
    PageTableCorrupted,
    StackRollbackFailed,
    KernelPermissionsMismatch,
    HhdmPermissionsMismatch(Option<PagePermissions>),
    HhdmOverlapsKernel,
    MemoryMap(MemoryMapError),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PagePermissions {
    pub writable: bool,
    pub executable: bool,
    pub user_accessible: bool,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct MappingAudit {
    pub leaf_mappings: u64,
    pub writable_executable_mappings: u64,
    pub user_accessible_mappings: u64,
    pub executable_non_kernel_mappings: u64,
    pub unclassified_mappings: u64,
    pub first_unclassified_address: Option<u64>,
    pub first_unclassified_permissions: Option<PagePermissions>,
}

pub struct PageTableManager<'a, 'entries, 'recycled> {
    allocator: &'a mut FrameAllocator<'entries, 'recycled>,
    root_frame: u64,
    hhdm_offset: u64,
    nx_enabled: bool,
    owned_tables: [u64; OWNED_TABLE_CAPACITY],
    owned_table_count: usize,
}

pub fn enable_protections() -> Result<(), Error> {
    let max_extended_leaf = core::arch::x86_64::__cpuid(0x8000_0000).eax;
    if max_extended_leaf < 0x8000_0001 {
        return Err(Error::NxUnsupported);
    }
    let features = core::arch::x86_64::__cpuid(0x8000_0001);
    if features.edx & (1 << 20) == 0 {
        return Err(Error::NxUnsupported);
    }

    let mut efer = read_msr(EFER_MSR);
    efer |= EFER_NXE;
    write_msr(EFER_MSR, efer);

    let cr0: u64;
    unsafe {
        asm!("mov {}, cr0", out(reg) cr0, options(nomem, nostack, preserves_flags));
        asm!(
            "mov cr0, {}",
            in(reg) cr0 | CR0_WRITE_PROTECT,
            options(nomem, nostack, preserves_flags)
        );
    }

    if read_msr(EFER_MSR) & EFER_NXE == 0 {
        return Err(Error::ProtectionSetupFailed);
    }
    let verified_cr0: u64;
    unsafe {
        asm!(
            "mov {}, cr0",
            out(reg) verified_cr0,
            options(nomem, nostack, preserves_flags)
        );
    }
    if verified_cr0 & CR0_WRITE_PROTECT == 0 {
        return Err(Error::ProtectionSetupFailed);
    }
    Ok(())
}

impl<'a, 'entries, 'recycled> PageTableManager<'a, 'entries, 'recycled> {
    pub fn new(
        allocator: &'a mut FrameAllocator<'entries, 'recycled>,
        hhdm_offset: u64,
    ) -> Result<Self, Error> {
        let cr4: u64;
        let cr3: u64;
        unsafe {
            asm!("mov {}, cr4", out(reg) cr4, options(nomem, nostack, preserves_flags));
            asm!("mov {}, cr3", out(reg) cr3, options(nomem, nostack, preserves_flags));
        }
        if cr4 & (1 << 12) != 0 {
            return Err(Error::UnsupportedPagingMode);
        }
        let nx_enabled = read_msr(EFER_MSR) & EFER_NXE != 0;

        Ok(Self {
            allocator,
            root_frame: cr3 & ADDRESS_MASK,
            hhdm_offset,
            nx_enabled,
            owned_tables: [0; OWNED_TABLE_CAPACITY],
            owned_table_count: 0,
        })
    }

    pub fn allocate_frame(&mut self) -> Result<Option<u64>, MemoryMapError> {
        self.allocator.allocate_frame()
    }

    pub fn release_frame(&mut self, frame: u64) -> Result<(), MemoryMapError> {
        self.allocator.release_frame(frame)
    }

    pub fn release_frames(&mut self, frames: &[u64]) -> Result<(), MemoryMapError> {
        self.allocator.release_frames(frames)
    }

    pub fn first_free_virtual_page(&self) -> Result<u64, Error> {
        self.find_free_virtual_range(1)
    }

    pub fn find_free_virtual_range(&self, page_count: usize) -> Result<u64, Error> {
        if page_count == 0 {
            return Err(Error::NoFreeVirtualAddress);
        }
        for candidate in TEST_VIRTUAL_ADDRESSES {
            let mut range_is_free = true;
            for page_index in 0..page_count {
                let offset = (page_index as u64)
                    .checked_mul(PAGE_SIZE)
                    .ok_or(Error::AddressNotCanonical)?;
                let address = candidate
                    .checked_add(offset)
                    .ok_or(Error::AddressNotCanonical)?;
                if self.translate(address)?.is_some() {
                    range_is_free = false;
                    break;
                }
            }
            if range_is_free {
                return Ok(candidate);
            }
        }
        Err(Error::NoFreeVirtualAddress)
    }

    pub fn translate(&self, virtual_address: u64) -> Result<Option<u64>, Error> {
        let indexes = page_indexes(virtual_address)?;
        let mut table_frame = self.root_frame;

        for (level, index) in indexes.iter().enumerate() {
            let entry = self.read_entry(table_frame, *index)?;
            if entry & ENTRY_PRESENT == 0 {
                return Ok(None);
            }

            if level == 1 && entry & ENTRY_HUGE != 0 {
                return Ok(Some(huge_page_address(entry, virtual_address, 30)));
            }
            if level == 2 && entry & ENTRY_HUGE != 0 {
                return Ok(Some(huge_page_address(entry, virtual_address, 21)));
            }
            if level == 3 {
                return Ok(Some(
                    (entry & ADDRESS_MASK) | (virtual_address & (PAGE_SIZE - 1)),
                ));
            }

            table_frame = entry & ADDRESS_MASK;
        }

        Ok(None)
    }

    pub fn permissions_at(&self, virtual_address: u64) -> Result<Option<PagePermissions>, Error> {
        if !is_canonical(virtual_address) {
            return Err(Error::AddressNotCanonical);
        }
        let indexes = [
            ((virtual_address >> 39) & INDEX_MASK) as usize,
            ((virtual_address >> 30) & INDEX_MASK) as usize,
            ((virtual_address >> 21) & INDEX_MASK) as usize,
            ((virtual_address >> 12) & INDEX_MASK) as usize,
        ];
        let mut table_frame = self.root_frame;
        let mut permissions = PagePermissions {
            writable: true,
            executable: true,
            user_accessible: true,
        };

        for (level, index) in indexes.iter().enumerate() {
            let entry = self.read_entry(table_frame, *index)?;
            if entry & ENTRY_PRESENT == 0 {
                return Ok(None);
            }
            permissions.writable &= entry & ENTRY_WRITABLE != 0;
            permissions.executable &= entry & ENTRY_NO_EXECUTE == 0;
            permissions.user_accessible &= entry & ENTRY_USER != 0;
            if level == 3 || ((level == 1 || level == 2) && entry & ENTRY_HUGE != 0) {
                return Ok(Some(permissions));
            }
            table_frame = entry & ADDRESS_MASK;
        }
        Ok(None)
    }

    fn allocate_zeroed_frame(&mut self) -> Result<u64, Error> {
        let (frame, table_address) = allocate_frame_alias(self.allocator, self.hhdm_offset)?;
        unsafe {
            core::ptr::write_bytes(table_address as *mut u8, 0, PAGE_SIZE as usize);
        }
        Ok(frame)
    }

    fn read_entry(&self, table_frame: u64, index: usize) -> Result<u64, Error> {
        let table = self.physical_to_virtual(table_frame)? as *const u64;
        Ok(unsafe { core::ptr::read_volatile(table.add(index)) })
    }

    fn write_entry(&self, table_frame: u64, index: usize, value: u64) -> Result<(), Error> {
        let table = self.physical_to_virtual(table_frame)? as *mut u64;
        unsafe {
            core::ptr::write_volatile(table.add(index), value);
        }
        Ok(())
    }

    fn table_is_empty_except(&self, table_frame: u64, ignored_index: usize) -> Result<bool, Error> {
        for index in 0..512 {
            if index != ignored_index && self.read_entry(table_frame, index)? & ENTRY_PRESENT != 0 {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn owns_table(&self, frame: u64) -> bool {
        self.owned_tables[..self.owned_table_count].contains(&frame)
    }

    fn remove_owned_table(&mut self, frame: u64) {
        let index = self.owned_tables[..self.owned_table_count]
            .iter()
            .position(|owned| *owned == frame)
            .expect("reclaimed page table must be owned");
        self.owned_table_count -= 1;
        self.owned_tables[index] = self.owned_tables[self.owned_table_count];
    }

    fn physical_to_virtual(&self, physical_address: u64) -> Result<u64, Error> {
        let address = self
            .hhdm_offset
            .checked_add(physical_address)
            .ok_or(Error::InvalidHhdm)?;
        if !is_canonical(address) {
            return Err(Error::InvalidHhdm);
        }
        // The frame comes from CR3 or the Limine memory map, both reachable through HHDM.
        Ok(address)
    }
}

pub fn self_test(allocator: &mut FrameAllocator<'_, '_>, hhdm_offset: u64) -> Result<(), Error> {
    let physical_address = allocator
        .allocate_frame()
        .map_err(Error::MemoryMap)?
        .ok_or(Error::OutOfMemory)?;

    let mut manager = PageTableManager::new(allocator, hhdm_offset)?;
    let virtual_address = manager.first_free_virtual_page()?;

    let physical_alias = manager.physical_to_virtual(physical_address)? as *mut u8;
    unsafe {
        core::ptr::write_volatile(physical_alias, 0);
    }
    manager.map_page(virtual_address, physical_address, PageFlags::Writable)?;
    let mapped = manager.translate(virtual_address)?;
    let mapped = mapped.ok_or(Error::NoFreeVirtualAddress)?;
    if mapped != physical_address {
        return Err(Error::PhysicalAddressOutOfRange);
    }

    let test_page = virtual_address as *mut u8;
    unsafe {
        core::ptr::write_volatile(test_page, 0xA5);
        if core::ptr::read_volatile(test_page) != 0xA5 {
            return Err(Error::PhysicalAddressOutOfRange);
        }
    }
    let result = manager.unmap_page(virtual_address)?;
    unsafe {
        core::ptr::write_volatile(physical_alias, 0);
    }
    if result != Some(physical_address) || manager.translate(virtual_address)? != None {
        return Err(Error::NoFreeVirtualAddress);
    }
    if manager.owned_table_count != 0 {
        return Err(Error::PageTablesNotReclaimed);
    }
    drop(manager);
    allocator
        .release_frame(physical_address)
        .map_err(Error::MemoryMap)?;
    if allocator.allocate_frame().map_err(Error::MemoryMap)? != Some(physical_address) {
        return Err(Error::FrameReuseFailed);
    }
    Ok(())
}

fn allocate_frame_alias(
    allocator: &mut FrameAllocator<'_, '_>,
    hhdm_offset: u64,
) -> Result<(u64, u64), Error> {
    let frame = allocator
        .allocate_frame()
        .map_err(Error::MemoryMap)?
        .ok_or(Error::OutOfMemory)?;
    let alias = validate_physical_address(frame).and_then(|()| {
        let address = hhdm_offset.checked_add(frame).ok_or(Error::InvalidHhdm)?;
        if !is_canonical(address) {
            return Err(Error::InvalidHhdm);
        }
        Ok(address)
    });

    match alias {
        Ok(address) => Ok((frame, address)),
        Err(error) => {
            allocator.release_frame(frame).map_err(Error::MemoryMap)?;
            Err(error)
        }
    }
}

fn page_indexes(virtual_address: u64) -> Result<[usize; 4], Error> {
    if !is_canonical(virtual_address) {
        return Err(Error::AddressNotCanonical);
    }
    if virtual_address & (PAGE_SIZE - 1) != 0 {
        return Err(Error::AddressNotAligned);
    }

    Ok([
        ((virtual_address >> 39) & INDEX_MASK) as usize,
        ((virtual_address >> 30) & INDEX_MASK) as usize,
        ((virtual_address >> 21) & INDEX_MASK) as usize,
        ((virtual_address >> 12) & INDEX_MASK) as usize,
    ])
}

fn page_flags(flags: PageFlags, nx_enabled: bool) -> Result<u64, Error> {
    let device = flags == PageFlags::Device;
    let writable = matches!(flags, PageFlags::Writable | PageFlags::Device);
    let executable = flags == PageFlags::ReadOnlyExecutable;
    if !nx_enabled && !executable {
        return Err(Error::NxUnsupported);
    }

    Ok(ENTRY_PRESENT
        | (if writable { ENTRY_WRITABLE } else { 0 })
        | (if executable { 0 } else { ENTRY_NO_EXECUTE })
        | (if device {
            ENTRY_WRITE_THROUGH | ENTRY_CACHE_DISABLE
        } else {
            0
        }))
}

pub fn verify_kernel_image_permissions(
    allocator: &mut FrameAllocator<'_, '_>,
    hhdm_offset: u64,
    text_start: u64,
    rodata_start: u64,
    data_start: u64,
) -> Result<(), Error> {
    let manager = PageTableManager::new(allocator, hhdm_offset)?;
    let expected = [
        (
            text_start,
            PagePermissions {
                writable: false,
                executable: true,
                user_accessible: false,
            },
        ),
        (
            rodata_start,
            PagePermissions {
                writable: false,
                executable: false,
                user_accessible: false,
            },
        ),
        (
            data_start,
            PagePermissions {
                writable: true,
                executable: false,
                user_accessible: false,
            },
        ),
    ];

    for (address, expected_permissions) in expected {
        if manager.permissions_at(address)? != Some(expected_permissions) {
            return Err(Error::KernelPermissionsMismatch);
        }
    }
    Ok(())
}

pub fn verify_hhdm_page_permissions(
    allocator: &mut FrameAllocator<'_, '_>,
    hhdm_offset: u64,
    physical_address: u64,
) -> Result<(), Error> {
    validate_physical_address(physical_address)?;
    let virtual_address = hhdm_offset
        .checked_add(physical_address)
        .ok_or(Error::InvalidHhdm)?;
    if !is_canonical(virtual_address) {
        return Err(Error::InvalidHhdm);
    }

    let manager = PageTableManager::new(allocator, hhdm_offset)?;
    let expected = PagePermissions {
        writable: true,
        executable: false,
        user_accessible: false,
    };
    let actual = manager.permissions_at(virtual_address)?;
    if actual != Some(expected) {
        return Err(Error::HhdmPermissionsMismatch(actual));
    }
    Ok(())
}

fn is_canonical(address: u64) -> bool {
    let sign_extended = address >> 47;
    sign_extended == 0 || sign_extended == 0x1_FFFF
}

fn canonicalize(address: u64) -> u64 {
    if address & (1 << 47) != 0 {
        address | 0xFFFF_0000_0000_0000
    } else {
        address
    }
}

fn validate_physical_address(address: u64) -> Result<(), Error> {
    if address & (PAGE_SIZE - 1) != 0 {
        return Err(Error::AddressNotAligned);
    }
    if address & !ADDRESS_MASK != 0 {
        return Err(Error::PhysicalAddressOutOfRange);
    }
    Ok(())
}

fn huge_page_address(entry: u64, virtual_address: u64, page_shift: u32) -> u64 {
    let offset_mask = (1 << page_shift) - 1;
    (entry & ADDRESS_MASK & !offset_mask) | (virtual_address & offset_mask)
}

fn read_msr(register: u32) -> u64 {
    let low: u32;
    let high: u32;
    unsafe {
        asm!(
            "rdmsr",
            in("ecx") register,
            out("eax") low,
            out("edx") high,
            options(nomem, nostack, preserves_flags)
        );
    }
    (u64::from(high) << 32) | u64::from(low)
}

fn write_msr(register: u32, value: u64) {
    unsafe {
        asm!(
            "wrmsr",
            in("ecx") register,
            in("eax") value as u32,
            in("edx") (value >> 32) as u32,
            options(nomem, nostack, preserves_flags)
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use limine::memory_map::{Entry, EntryType};

    #[test]
    fn page_indexes_split_canonical_addresses() {
        assert_eq!(page_indexes(0xFFFF_FF00_0000_0000), Ok([510, 0, 0, 0]));
        assert_eq!(
            page_indexes(0x0000_7FFF_FFFF_F000),
            Ok([255, 511, 511, 511])
        );
    }

    #[test]
    fn rejects_noncanonical_or_unaligned_virtual_addresses() {
        assert_eq!(
            page_indexes(0x0001_0000_0000_0000),
            Err(Error::AddressNotCanonical)
        );
        assert_eq!(
            page_indexes(0x0000_8000_0000_0000),
            Err(Error::AddressNotCanonical)
        );
        assert_eq!(
            page_indexes(0xFFFF_FF00_0000_0001),
            Err(Error::AddressNotAligned)
        );
    }

    #[test]
    fn validates_physical_page_addresses() {
        assert_eq!(
            validate_physical_address(0x1234),
            Err(Error::AddressNotAligned)
        );
        assert_eq!(
            validate_physical_address(ADDRESS_MASK + PAGE_SIZE),
            Err(Error::PhysicalAddressOutOfRange)
        );
        assert_eq!(validate_physical_address(0x1234_5000), Ok(()));
    }

    #[test]
    fn invalid_allocated_table_frame_is_returned_to_allocator() {
        let map = [Entry {
            base: ADDRESS_MASK + PAGE_SIZE,
            length: PAGE_SIZE,
            entry_type: EntryType::USABLE,
        }];
        let entries = [&map[0]];
        let mut recycled = [0; 1];
        let mut allocator = FrameAllocator::new(&entries, &mut recycled);
        let invalid_frame = ADDRESS_MASK + PAGE_SIZE;

        assert_eq!(
            allocate_frame_alias(&mut allocator, 0),
            Err(Error::PhysicalAddressOutOfRange)
        );
        assert_eq!(allocator.allocate_frame(), Ok(Some(invalid_frame)));
    }

    #[test]
    fn resolves_huge_page_offsets() {
        assert_eq!(
            huge_page_address(0x0000_0000_8000_0083, 0x0000_0000_8000_1234, 21),
            0x0000_0000_8000_1234
        );
    }

    #[test]
    fn page_flags_encode_write_and_execute_permissions() {
        assert_eq!(
            page_flags(PageFlags::ReadOnly, true),
            Ok(ENTRY_PRESENT | ENTRY_NO_EXECUTE)
        );
        assert_eq!(
            page_flags(PageFlags::Writable, true),
            Ok(ENTRY_PRESENT | ENTRY_WRITABLE | ENTRY_NO_EXECUTE)
        );
        assert_eq!(
            page_flags(PageFlags::ReadOnlyExecutable, true),
            Ok(ENTRY_PRESENT)
        );
        assert_eq!(
            page_flags(PageFlags::Device, true),
            Ok(ENTRY_PRESENT
                | ENTRY_WRITABLE
                | ENTRY_NO_EXECUTE
                | ENTRY_WRITE_THROUGH
                | ENTRY_CACHE_DISABLE)
        );
        assert_eq!(
            page_flags(PageFlags::Writable, false),
            Err(Error::NxUnsupported)
        );
        for flags in [
            PageFlags::ReadOnly,
            PageFlags::Writable,
            PageFlags::ReadOnlyExecutable,
            PageFlags::Device,
        ] {
            let entry = page_flags(flags, true).unwrap();
            assert!(entry & ENTRY_WRITABLE == 0 || entry & ENTRY_NO_EXECUTE != 0);
        }
    }
}
