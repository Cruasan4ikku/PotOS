use os_kernel::address_space;
use os_kernel::memory;
use os_kernel::paging;

use crate::platform::{report_address_space_error, report_paging_error};
use crate::{__kernel_text_start, arch, halt, serial, smp};

const USER_TEST_CODE_ADDRESS: u64 = 0x0040_0000;
const USER_TEST_STACK_ADDRESS: u64 = USER_TEST_CODE_ADDRESS + memory::PAGE_SIZE;
const USER_TEST_CODE: [u8; 9] = [0xB8, 0x54, 0x53, 0x52, 0x00, 0xCD, 0x80, 0x0F, 0x0B];
const USER_FAULT_CODE: [u8; 2] = [0x0F, 0x0B];

pub(super) fn verify_memory(hhdm_offset: u64) {
    let paging_self_test =
        memory::with_global_allocator(|allocator| paging::self_test(allocator, hhdm_offset));
    match paging_self_test {
        Ok(Ok(())) => serial::write_str("Memory: 4-KiB paging map/unmap passed\r\n"),
        Ok(Err(error)) => {
            report_paging_error(error);
            halt();
        }
        Err(_) => {
            serial::write_str("Memory: global frame allocator is unavailable\r\n");
            halt();
        }
    }

    let address_space_self_test = memory::with_global_allocator(|allocator| {
        address_space::self_test(
            allocator,
            hhdm_offset,
            core::ptr::addr_of!(__kernel_text_start) as u64,
            0,
        )
    });
    match address_space_self_test {
        Ok(Ok(())) => {
            serial::write_str(
                "Memory: CR3 switching and sibling address-space isolation passed\r\n",
            );
            serial::write_str(
                "Memory: active-address-space tracking and teardown guard passed\r\n",
            );
        }
        Ok(Err(error)) => {
            report_address_space_error(error);
            halt();
        }
        Err(_) => {
            serial::write_str("Memory: global frame allocator is unavailable\r\n");
            halt();
        }
    }
}

pub(super) fn verify_ring3(hhdm_offset: u64) {
    let ring3_self_test = memory::with_global_allocator(|allocator| {
        let mut address_space = match address_space::AddressSpace::new(allocator, hhdm_offset) {
            Ok(address_space) => address_space,
            Err(error) => return Err(error),
        };
        let execution = (|| {
            let code = address_space.allocate_user_page(
                allocator,
                USER_TEST_CODE_ADDRESS,
                address_space::UserPageFlags::Executable,
            )?;
            address_space.allocate_user_page(
                allocator,
                USER_TEST_STACK_ADDRESS,
                address_space::UserPageFlags::Writable,
            )?;
            unsafe {
                core::ptr::copy_nonoverlapping(USER_TEST_CODE.as_ptr(), code, USER_TEST_CODE.len());
            }

            let user_stack = (USER_TEST_STACK_ADDRESS + memory::PAGE_SIZE - 16) as usize;
            let syscall_passed = {
                let _active = address_space.activate(smp::current_cpu_index())?;
                arch::x86_64::run_user_mode_test(USER_TEST_CODE_ADDRESS as usize, user_stack)
            };
            if !syscall_passed {
                return Ok(false);
            }

            unsafe {
                core::ptr::copy_nonoverlapping(
                    USER_FAULT_CODE.as_ptr(),
                    code,
                    USER_FAULT_CODE.len(),
                );
            }
            let fault_contained = {
                let _active = address_space.activate(smp::current_cpu_index())?;
                !arch::x86_64::run_user_mode_test(USER_TEST_CODE_ADDRESS as usize, user_stack)
            };
            Ok(fault_contained)
        })();
        if !address_space.destroy(allocator)? {
            return Err(address_space::Error::MemoryMap(
                memory::MemoryMapError::RecycleListFull,
            ));
        }
        execution
    });
    match ring3_self_test {
        Ok(Ok(true)) => {
            serial::write_str("Ring 3: syscall return and user-fault containment passed\r\n");
        }
        Ok(Ok(false)) => {
            serial::write_str("Ring 3: syscall exit round-trip failed\r\n");
            halt();
        }
        Ok(Err(error)) => {
            report_address_space_error(error);
            halt();
        }
        Err(_) => {
            serial::write_str("Ring 3: global frame allocator is unavailable\r\n");
            halt();
        }
    }
}
