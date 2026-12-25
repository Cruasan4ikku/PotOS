use os_kernel::memory;

use crate::{halt, platform, serial};

pub(super) fn grow_kernel_heap(start: *mut u8, old_size: usize, new_size: usize) -> bool {
    let hhdm_offset = super::state::current_hhdm_offset();
    match memory::with_global_allocator(|allocator| {
        os_kernel::heap::map_growth(allocator, hhdm_offset, start, old_size, new_size)
    }) {
        Ok(Ok(())) => true,
        Ok(Err(error)) => {
            platform::report_heap_error(error);
            if error == os_kernel::heap::Error::RollbackFailed {
                halt();
            }
            false
        }
        Err(_) => {
            serial::write_str("Heap: global frame allocator is unavailable\r\n");
            false
        }
    }
}
