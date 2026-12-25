use super::{Error, PAGE_SIZE, PageFlags, PagePermissions, PageTableManager, is_canonical};

const KERNEL_STACK_PAGE_COUNT: usize = 4;
const BOOTSTRAP_STACK_PAGE_COUNT: usize = 16;

pub fn map_kernel_stack(
    manager: &mut PageTableManager<'_, '_, '_>,
    guard_page: u64,
) -> Result<u64, Error> {
    map_kernel_stack_with_page_count(manager, guard_page, KERNEL_STACK_PAGE_COUNT)
}

pub fn map_kernel_bootstrap_stack(
    manager: &mut PageTableManager<'_, '_, '_>,
    guard_page: u64,
) -> Result<u64, Error> {
    map_kernel_stack_with_page_count(manager, guard_page, BOOTSTRAP_STACK_PAGE_COUNT)
}

fn map_kernel_stack_with_page_count(
    manager: &mut PageTableManager<'_, '_, '_>,
    guard_page: u64,
    page_count: usize,
) -> Result<u64, Error> {
    if guard_page & (PAGE_SIZE - 1) != 0 || !is_canonical(guard_page) {
        return Err(Error::AddressNotAligned);
    }
    let stack_start = guard_page
        .checked_add(PAGE_SIZE)
        .ok_or(Error::AddressNotCanonical)?;
    let stack_top = stack_start
        .checked_add(page_count as u64 * PAGE_SIZE)
        .ok_or(Error::AddressNotCanonical)?;
    if !is_canonical(stack_top - 1) {
        return Err(Error::AddressNotCanonical);
    }
    for page_index in 0..=page_count {
        let address = guard_page + page_index as u64 * PAGE_SIZE;
        if manager.translate(address)?.is_some() {
            return Err(Error::AlreadyMapped);
        }
    }

    let mut frames = [0; BOOTSTRAP_STACK_PAGE_COUNT];
    let mut allocated_count = 0;
    while allocated_count < page_count {
        let frame = match manager.allocate_frame() {
            Ok(Some(frame)) => frame,
            Ok(None) => {
                manager
                    .release_frames(&frames[..allocated_count])
                    .map_err(|_| Error::StackRollbackFailed)?;
                return Err(Error::OutOfMemory);
            }
            Err(error) => {
                manager
                    .release_frames(&frames[..allocated_count])
                    .map_err(|_| Error::StackRollbackFailed)?;
                return Err(Error::MemoryMap(error));
            }
        };
        frames[allocated_count] = frame;
        allocated_count += 1;
        let alias = match manager.physical_to_virtual(frame) {
            Ok(alias) => alias,
            Err(error) => {
                manager
                    .release_frames(&frames[..allocated_count])
                    .map_err(|_| Error::StackRollbackFailed)?;
                return Err(error);
            }
        };
        unsafe {
            core::ptr::write_bytes(alias as *mut u8, 0, PAGE_SIZE as usize);
        }
    }

    let mut mapped_count = 0;
    while mapped_count < page_count {
        let address = stack_start + mapped_count as u64 * PAGE_SIZE;
        if let Err(error) = manager.map_page(address, frames[mapped_count], PageFlags::Writable) {
            for page_index in (0..mapped_count).rev() {
                let mapped_address = stack_start + page_index as u64 * PAGE_SIZE;
                match manager.unmap_page(mapped_address) {
                    Ok(Some(frame)) if frame == frames[page_index] => {}
                    _ => return Err(Error::StackRollbackFailed),
                }
            }
            manager
                .release_frames(&frames[..page_count])
                .map_err(|_| Error::StackRollbackFailed)?;
            return Err(error);
        }
        mapped_count += 1;
    }

    if manager.translate(guard_page)?.is_some() {
        return Err(Error::StackRollbackFailed);
    }
    let expected_permissions = PagePermissions {
        writable: true,
        executable: false,
        user_accessible: false,
    };
    for (page_index, frame) in frames[..page_count].iter().copied().enumerate() {
        let address = stack_start + page_index as u64 * PAGE_SIZE;
        if manager.translate(address)? != Some(frame)
            || manager.permissions_at(address)? != Some(expected_permissions)
        {
            return Err(Error::StackRollbackFailed);
        }
    }
    Ok(stack_top)
}
