use os_kernel::memory;
use os_kernel::paging;

use crate::boot::KernelBootstrapContext;
use crate::platform::{
    discover_pci_topology, report_heap_error, report_memory_error, report_paging_error,
    verify_and_zero_frame,
};
use crate::{
    __kernel_data_end, __kernel_data_start, __kernel_rodata_start, __kernel_text_start, arch, halt,
    scheduler, serial, smp,
};

pub(super) fn run() -> ! {
    match paging::enable_protections() {
        Ok(()) => serial::write_str("Paging: NX and supervisor write-protect enabled\r\n"),
        Err(error) => {
            report_paging_error(error);
            halt();
        }
    }
    discover_pci_topology();
    let smp_status = match super::requests::MP_REQUEST.get_response() {
        Some(response) => match smp::start(response) {
            Ok(status) if status.online_cpus + status.parked_cpus == status.total_cpus => {
                serial::write_str("SMP: ");
                serial::write_decimal(status.online_cpus as u64);
                serial::write_str(" CPUs schedulable; ");
                serial::write_decimal(status.parked_cpus as u64);
                serial::write_str(" excess APs parked\r\n");
                Some(status)
            }
            Ok(status) => {
                serial::write_str("SMP: only ");
                serial::write_decimal(status.online_cpus as u64);
                serial::write_str(" CPUs schedulable and ");
                serial::write_decimal(status.parked_cpus as u64);
                serial::write_str(" parked out of ");
                serial::write_decimal(status.total_cpus as u64);
                serial::write_str(" reported CPUs; stopping safely\r\n");
                halt();
            }
            Err(smp::Error::EmptyCpuList) => {
                serial::write_str("SMP: Limine returned an empty CPU list\r\n");
                halt();
            }
            Err(smp::Error::BootProcessorMissing) => {
                serial::write_str("SMP: Limine CPU list does not contain the BSP\r\n");
                halt();
            }
        },
        None => {
            smp::use_bsp_only();
            serial::write_str("SMP: Limine MP response unavailable; BSP only\r\n");
            None
        }
    };
    let expected_descriptor_cpus = smp_status.map_or(1, |status| status.online_cpus);
    if arch::x86_64::descriptor_cpu_count() != expected_descriptor_cpus {
        serial::write_str("GDT/TSS: per-CPU initialization is incomplete\r\n");
        halt();
    }
    serial::write_str("GDT/TSS: per-CPU tables loaded on ");
    serial::write_decimal(expected_descriptor_cpus as u64);
    serial::write_str(" CPUs\r\n");

    let Some(memory_response) = super::requests::MEMORY_MAP_REQUEST.get_response() else {
        serial::write_str("Memory: Limine did not provide a memory map\r\n");
        halt();
    };
    let Some(hhdm_response) = super::requests::HHDM_REQUEST.get_response() else {
        serial::write_str("Memory: Limine did not provide an HHDM mapping\r\n");
        halt();
    };

    let entries = memory_response.entries();
    let physical_address_limit = match memory::physical_address_limit(entries) {
        Ok(limit) => limit,
        Err(error) => {
            report_memory_error(error);
            halt();
        }
    };
    let summary = match memory::summarize(entries) {
        Ok(summary) => summary,
        Err(error) => {
            report_memory_error(error);
            halt();
        }
    };
    let hhdm_offset = hhdm_response.offset();
    super::state::set_current_hhdm_offset(hhdm_offset);

    serial::write_str("Memory: ");
    serial::write_decimal(summary.allocatable_bytes / (1024 * 1024));
    serial::write_str(" MiB in ");
    serial::write_decimal(summary.usable_regions as u64);
    serial::write_str(" usable regions\r\n");

    if memory::initialize_global(entries).is_err() {
        serial::write_str("Memory: global frame allocator initialization failed\r\n");
        halt();
    }

    let kernel_permissions = memory::with_global_allocator(|allocator| {
        paging::verify_kernel_image_permissions(
            allocator,
            hhdm_offset,
            core::ptr::addr_of!(__kernel_text_start) as u64,
            core::ptr::addr_of!(__kernel_rodata_start) as u64,
            core::ptr::addr_of!(__kernel_data_start) as u64,
        )
    });
    match kernel_permissions {
        Ok(Ok(())) => {
            serial::write_str("Paging: kernel RX/R/RW supervisor mappings verified\r\n");
        }
        Ok(Err(error)) => {
            report_paging_error(error);
            halt();
        }
        Err(_) => {
            serial::write_str("Paging: global frame allocator is unavailable\r\n");
            halt();
        }
    }

    let hhdm_protection = memory::with_global_allocator(|allocator| {
        let mut manager = paging::PageTableManager::new(allocator, hhdm_offset)?;
        manager.protect_hhdm_no_execute(
            physical_address_limit,
            core::ptr::addr_of!(__kernel_text_start) as u64,
            core::ptr::addr_of!(__kernel_data_end) as u64,
        )
    });
    match hhdm_protection {
        Ok(Ok(())) => {
            serial::write_str("Paging: HHDM memory-map range marked non-executable\r\n");
        }
        Ok(Err(error)) => {
            report_paging_error(error);
            halt();
        }
        Err(_) => {
            serial::write_str("Paging: global frame allocator is unavailable\r\n");
            halt();
        }
    }

    let initial_mapping_audit = memory::with_global_allocator(|allocator| {
        let manager = paging::PageTableManager::new(allocator, hhdm_offset)?;
        manager.audit_mappings(
            core::ptr::addr_of!(__kernel_text_start) as u64,
            core::ptr::addr_of!(__kernel_data_end) as u64,
            hhdm_offset,
            physical_address_limit,
        )
    });
    let initial_mapping_audit = match initial_mapping_audit {
        Ok(Ok(audit)) => audit,
        Ok(Err(error)) => {
            report_paging_error(error);
            halt();
        }
        Err(_) => {
            serial::write_str("Paging: global frame allocator is unavailable\r\n");
            halt();
        }
    };
    serial::write_str("Paging: initial map audit leaves=");
    serial::write_decimal(initial_mapping_audit.leaf_mappings);
    serial::write_str(" W+X=");
    serial::write_decimal(initial_mapping_audit.writable_executable_mappings);
    serial::write_str(" user=");
    serial::write_decimal(initial_mapping_audit.user_accessible_mappings);
    serial::write_str(" executable-outside-kernel=");
    serial::write_decimal(initial_mapping_audit.executable_non_kernel_mappings);
    serial::write_str(" other=");
    serial::write_decimal(initial_mapping_audit.unclassified_mappings);
    serial::write_str("\r\n");
    if let Some(address) = initial_mapping_audit.first_unclassified_address {
        serial::write_str("Paging: first other mapping at ");
        serial::write_hex(address);
        if let Some(permissions) = initial_mapping_audit.first_unclassified_permissions {
            serial::write_str(if permissions.writable { " RW" } else { " RO" });
            serial::write_str(if permissions.executable { "/X" } else { "/NX" });
            serial::write_str(if permissions.user_accessible {
                "/user\r\n"
            } else {
                "/supervisor\r\n"
            });
        } else {
            serial::write_str("\r\n");
        }
    }
    if initial_mapping_audit.writable_executable_mappings != 0
        || initial_mapping_audit.user_accessible_mappings != 0
        || initial_mapping_audit.executable_non_kernel_mappings != 0
    {
        serial::write_str("Paging: unsafe initial mapping permissions detected\r\n");
        halt();
    }

    match memory::with_global_allocator(|allocator| allocator.allocate_frame()) {
        Ok(Ok(Some(frame))) => {
            let hhdm_permissions = memory::with_global_allocator(|allocator| {
                paging::verify_hhdm_page_permissions(allocator, hhdm_offset, frame)
            });
            match hhdm_permissions {
                Ok(Ok(())) => {
                    serial::write_str(
                        "Paging: HHDM RAM writable/NX supervisor mapping verified\r\n",
                    );
                }
                Ok(Err(error)) => {
                    report_paging_error(error);
                    halt();
                }
                Err(_) => {
                    serial::write_str("Paging: global frame allocator is unavailable\r\n");
                    halt();
                }
            }
            if verify_and_zero_frame(frame, hhdm_offset).is_err() {
                serial::write_str("Memory: first frame failed HHDM access test\r\n");
                halt();
            }
            serial::write_str("Memory: first frame passed HHDM test at ");
            serial::write_hex(frame);
            serial::write_str("\r\n");
        }
        Ok(Ok(None)) => {
            serial::write_str("Memory: no usable frame is available\r\n");
        }
        Ok(Err(error)) => {
            report_memory_error(error);
            halt();
        }
        Err(_) => {
            serial::write_str("Memory: global frame allocator is unavailable\r\n");
            halt();
        }
    }

    let heap_initialization = memory::with_global_allocator(|allocator| {
        os_kernel::heap::initialize(allocator, hhdm_offset, super::heap::grow_kernel_heap)
    });
    match heap_initialization {
        Ok(Ok(())) => {}
        Ok(Err(error)) => {
            report_heap_error(error);
            halt();
        }
        Err(_) => {
            serial::write_str("Heap: global frame allocator is unavailable\r\n");
            halt();
        }
    }
    match os_kernel::heap::self_test() {
        Ok(()) => {
            serial::write_str("Heap: physical-frame growth passed; ");
            serial::write_decimal((os_kernel::heap::KERNEL_HEAP.committed_size() / 1024) as u64);
            serial::write_str(" KiB committed\r\n");
        }
        Err(error) => {
            report_heap_error(error);
            halt();
        }
    }

    let context = KernelBootstrapContext {
        hhdm_offset,
        summary,
        smp_status,
    };
    let bootstrap_stack_top = match scheduler::allocate_guarded_bootstrap_stack(0) {
        Ok(stack_top) => stack_top,
        Err(scheduler::Error::StackRollbackFailed) => {
            serial::write_str("Memory: guarded bootstrap-stack rollback failed\r\n");
            halt();
        }
        Err(_) => {
            serial::write_str("Memory: guarded bootstrap-stack allocation failed\r\n");
            halt();
        }
    };
    unsafe {
        arch::x86_64::switch_stack_and_call(
            bootstrap_stack_top,
            continue_kernel_boot,
            &context as *const KernelBootstrapContext as usize,
        );
    }
}

pub(super) extern "C" fn continue_kernel_boot(context_address: usize) -> ! {
    let context = unsafe { (context_address as *const KernelBootstrapContext).read() };
    super::guarded::run_kernel_guarded(context)
}
