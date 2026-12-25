use os_kernel::initramfs;

use crate::boot::requests::BootModuleError;
use crate::platform::report_initramfs_error;
use crate::{DEFAULT_USER_PROGRAM_PATH, arch, halt, scheduler, serial, smp, user_program};

const SECOND_USER_PROGRAM_PATH: &str = "bin/hello-second.elf";

pub(super) fn launch_initial_users() {
    let initramfs_bytes = match super::requests::initramfs_from_limine() {
        Ok(bytes) => bytes,
        Err(BootModuleError::MissingModule) => {
            serial::write_str("Initramfs: Limine did not provide a module\r\n");
            halt();
        }
        Err(BootModuleError::InvalidModule) => {
            serial::write_str("Initramfs: invalid module count, address, or size\r\n");
            halt();
        }
    };
    let elf_bytes = match initramfs::find_file(initramfs_bytes, DEFAULT_USER_PROGRAM_PATH) {
        Ok(bytes) => bytes,
        Err(error) => {
            report_initramfs_error(error);
            halt();
        }
    };
    user_program::set_initramfs_archive(initramfs_bytes);
    match scheduler::initialize_cpu(0) {
        Ok(()) => {}
        Err(scheduler::Error::StackAllocationFailed) => {
            serial::write_str("Scheduler: guarded kernel-stack allocation failed\r\n");
            halt();
        }
        Err(scheduler::Error::StackRollbackFailed) => {
            serial::write_str("Scheduler: guarded kernel-stack rollback failed\r\n");
            halt();
        }
        Err(scheduler::Error::AlreadyInitialized) => {
            serial::write_str("Scheduler: BSP scheduler was already initialized\r\n");
            halt();
        }
        Err(_) => {
            serial::write_str("Scheduler: BSP initialization failed\r\n");
            halt();
        }
    }
    if let Err(error) = user_program::launch_user_program_from_bytes(initramfs_bytes, elf_bytes) {
        user_program::report_user_program_error(error);
        halt();
    }
    if let Err(error) = user_program::launch_user_program(SECOND_USER_PROGRAM_PATH) {
        user_program::report_user_program_error(error);
        halt();
    }
}

pub(super) fn start_application_processors(
    smp_status: Option<smp::Status>,
    interrupt_controller: arch::x86_64::InterruptController,
) {
    let apic_ready = matches!(
        interrupt_controller,
        arch::x86_64::InterruptController::Apic { .. }
    );
    let start_application_processors =
        apic_ready && smp_status.is_some_and(|status| status.schedulable_cpus > 1);
    if !smp::mark_scheduler_online(0) {
        serial::write_str("SMP: failed to publish BSP scheduler state\r\n");
        halt();
    }
    arch::x86_64::enable_interrupts();
    smp::release_application_processors(start_application_processors);
    let scheduler_cpus = smp::wait_for_application_processors();
    let expected_scheduler_cpus = smp_status.map_or(1, |status| status.schedulable_cpus);
    if start_application_processors && scheduler_cpus == expected_scheduler_cpus {
        serial::write_str("SMP: scheduler active on ");
        serial::write_decimal(scheduler_cpus as u64);
        serial::write_str(" CPUs\r\n");
    } else if start_application_processors {
        serial::write_str("SMP: scheduler active on ");
        serial::write_decimal(scheduler_cpus as u64);
        serial::write_str(" of ");
        serial::write_decimal(expected_scheduler_cpus as u64);
        serial::write_str(" CPUs; AP initialization incomplete\r\n");
    } else {
        serial::write_str("SMP: AP scheduling disabled; BSP only\r\n");
    }
    if scheduler_cpus > 1 {
        let (requests, handled) = arch::x86_64::tlb_shootdown_counts();
        if requests == 0 || handled < requests {
            serial::write_str("Paging: multi-CPU TLB shootdown verification failed\r\n");
            halt();
        }
        serial::write_str("Paging: remote TLB shootdowns acknowledged; requests=");
        serial::write_decimal(requests);
        serial::write_str(" acknowledgements=");
        serial::write_decimal(handled);
        serial::write_str("\r\n");
    }
}
