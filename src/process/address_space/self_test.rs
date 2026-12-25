use crate::memory::{FrameAllocator, MemoryMapError, PAGE_SIZE};
use crate::paging::{self, PagePermissions};

use super::{ADDRESS_MASK, AddressSpace, Error, UserPageFlags, cpu_bit, read_cr3};

pub(super) fn run(
    allocator: &mut FrameAllocator<'_, '_>,
    hhdm_offset: u64,
    kernel_text_address: u64,
    cpu_index: usize,
) -> Result<(), Error> {
    const USER_TEST_ADDRESS: u64 = 0x0040_0000;
    const USER_CODE_TEST_ADDRESS: u64 = USER_TEST_ADDRESS + PAGE_SIZE;

    {
        let manager =
            paging::PageTableManager::new(allocator, hhdm_offset).map_err(Error::Paging)?;
        if manager
            .translate(USER_TEST_ADDRESS)
            .map_err(Error::Paging)?
            .is_some()
        {
            return Err(Error::AlreadyMapped);
        }
    }

    let mut first_space = AddressSpace::new(allocator, hhdm_offset)?;
    let mut second_space = match AddressSpace::new(allocator, hhdm_offset) {
        Ok(space) => space,
        Err(error) => {
            destroy_completely(&mut first_space, allocator)?;
            return Err(error);
        }
    };
    if first_space.root_frame() == second_space.root_frame() {
        destroy_completely(&mut first_space, allocator)?;
        destroy_completely(&mut second_space, allocator)?;
        return Err(Error::InvalidPagePermissions);
    }

    let kernel_root = read_cr3() & ADDRESS_MASK;
    let result = (|| {
        let kernel_permissions = first_space
            .permissions_at(kernel_text_address)?
            .ok_or(Error::AddressNotCanonical)?;
        if kernel_permissions.writable
            || !kernel_permissions.executable
            || kernel_permissions.user_accessible
        {
            return Err(Error::InvalidPagePermissions);
        }

        let first_data_alias = first_space.allocate_user_page(
            allocator,
            USER_TEST_ADDRESS,
            UserPageFlags::Writable,
        )?;
        let first_code_alias = first_space.allocate_user_page(
            allocator,
            USER_CODE_TEST_ADDRESS,
            UserPageFlags::Executable,
        )?;
        let second_data_alias = second_space.allocate_user_page(
            allocator,
            USER_TEST_ADDRESS,
            UserPageFlags::Writable,
        )?;
        if first_space.translate(USER_TEST_ADDRESS)? == second_space.translate(USER_TEST_ADDRESS)? {
            return Err(Error::InvalidPagePermissions);
        }
        unsafe {
            core::ptr::write_volatile(first_data_alias.add(PAGE_SIZE as usize - 1), 0xA5);
            core::ptr::write_volatile(first_code_alias, 0x5A);
        }
        let mut copied_user_bytes = [0; 2];
        first_space.copy_from_user(USER_TEST_ADDRESS + PAGE_SIZE - 1, &mut copied_user_bytes)?;
        if copied_user_bytes != [0xA5, 0x5A] {
            return Err(Error::InvalidPagePermissions);
        }
        if first_space.copy_from_user(USER_CODE_TEST_ADDRESS + PAGE_SIZE, &mut [0])
            != Err(Error::InvalidPagePermissions)
        {
            return Err(Error::InvalidPagePermissions);
        }
        if first_space.copy_from_user(kernel_text_address, &mut [0])
            != Err(Error::AddressNotCanonical)
        {
            return Err(Error::InvalidPagePermissions);
        }
        let expected_active_mask = cpu_bit(cpu_index)?;

        {
            let active = first_space.activate(cpu_index)?;
            if read_cr3() & ADDRESS_MASK != active.root_frame()
                || active.active_cpu_mask() != expected_active_mask
            {
                return Err(Error::InvalidPagePermissions);
            }
            let user_page = USER_TEST_ADDRESS as *mut u8;
            unsafe {
                core::ptr::write_volatile(user_page, 0xA5);
                if core::ptr::read_volatile(user_page) != 0xA5 {
                    return Err(Error::InvalidPagePermissions);
                }
            }

            let permissions = active
                .permissions_at(USER_TEST_ADDRESS)?
                .ok_or(Error::AddressNotCanonical)?;
            if permissions
                != (PagePermissions {
                    writable: true,
                    executable: false,
                    user_accessible: true,
                })
            {
                return Err(Error::InvalidPagePermissions);
            }
            let active_kernel_permissions = active
                .permissions_at(kernel_text_address)?
                .ok_or(Error::AddressNotCanonical)?;
            if active_kernel_permissions.user_accessible
                || !active_kernel_permissions.executable
                || active_kernel_permissions.writable
            {
                return Err(Error::InvalidPagePermissions);
            }
        }

        if read_cr3() & ADDRESS_MASK != kernel_root
            || first_space.active_cpu_mask() != 0
            || unsafe { core::ptr::read_volatile(first_data_alias) } != 0xA5
        {
            return Err(Error::InvalidPagePermissions);
        }

        {
            let active = second_space.activate(cpu_index)?;
            if read_cr3() & ADDRESS_MASK != active.root_frame()
                || active.active_cpu_mask() != expected_active_mask
            {
                return Err(Error::InvalidPagePermissions);
            }
            let user_page = USER_TEST_ADDRESS as *mut u8;
            unsafe {
                if core::ptr::read_volatile(user_page) != 0 {
                    return Err(Error::InvalidPagePermissions);
                }
                core::ptr::write_volatile(user_page, 0x5A);
            }
            let permissions = active
                .permissions_at(USER_TEST_ADDRESS)?
                .ok_or(Error::AddressNotCanonical)?;
            if permissions
                != (PagePermissions {
                    writable: true,
                    executable: false,
                    user_accessible: true,
                })
            {
                return Err(Error::InvalidPagePermissions);
            }
        }
        if read_cr3() & ADDRESS_MASK != kernel_root
            || second_space.active_cpu_mask() != 0
            || unsafe { core::ptr::read_volatile(second_data_alias) } != 0x5A
        {
            return Err(Error::InvalidPagePermissions);
        }

        {
            let active = first_space.activate(cpu_index)?;
            if active.active_cpu_mask() != expected_active_mask {
                return Err(Error::InvalidPagePermissions);
            }
            let user_page = USER_TEST_ADDRESS as *const u8;
            if unsafe { core::ptr::read_volatile(user_page) } != 0xA5 {
                return Err(Error::InvalidPagePermissions);
            }
            let code_permissions = active
                .permissions_at(USER_CODE_TEST_ADDRESS)?
                .ok_or(Error::AddressNotCanonical)?;
            if code_permissions
                != (PagePermissions {
                    writable: false,
                    executable: true,
                    user_accessible: true,
                })
            {
                return Err(Error::InvalidPagePermissions);
            }
        }
        if read_cr3() & ADDRESS_MASK != kernel_root || first_space.active_cpu_mask() != 0 {
            return Err(Error::InvalidPagePermissions);
        }

        first_space.mark_active_on_cpu(cpu_index)?;
        if first_space.destroy(allocator) != Err(Error::AddressSpaceActive)
            || first_space.active_cpu_mask() != expected_active_mask
        {
            return Err(Error::InvalidPagePermissions);
        }
        first_space.mark_inactive_on_cpu(cpu_index)?;
        {
            let _active = first_space.activate(cpu_index)?;
        }
        if read_cr3() & ADDRESS_MASK != kernel_root || first_space.active_cpu_mask() != 0 {
            return Err(Error::InvalidPagePermissions);
        }
        Ok(())
    })();
    let first_destroy_result = destroy_completely(&mut first_space, allocator);
    let second_destroy_result = destroy_completely(&mut second_space, allocator);
    result?;
    first_destroy_result?;
    second_destroy_result?;
    let manager = paging::PageTableManager::new(allocator, hhdm_offset).map_err(Error::Paging)?;
    if manager
        .translate(USER_TEST_ADDRESS)
        .map_err(Error::Paging)?
        .is_some()
    {
        return Err(Error::InvalidPagePermissions);
    }
    Ok(())
}

fn destroy_completely(
    address_space: &mut AddressSpace,
    allocator: &mut FrameAllocator<'_, '_>,
) -> Result<(), Error> {
    if address_space.destroy(allocator)? {
        Ok(())
    } else {
        Err(Error::MemoryMap(MemoryMapError::RecycleListFull))
    }
}
