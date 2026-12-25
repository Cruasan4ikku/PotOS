use crate::boot::KernelBootstrapContext;
use crate::{serial, shell};

pub(super) fn run_kernel_guarded(context: KernelBootstrapContext) -> ! {
    let hhdm_offset = context.hhdm_offset;
    let summary = context.summary;
    let smp_status = context.smp_status;
    serial::write_str("Memory: BSP switched to guarded bootstrap stack\r\n");

    super::self_tests::verify_memory(hhdm_offset);

    let devices = super::devices::initialize(hhdm_offset);
    let mut display = devices.display;
    let mut mouse = devices.mouse;
    let interrupt_controller = devices.interrupt_controller;

    super::self_tests::verify_ring3(hhdm_offset);
    super::processes::launch_initial_users();
    super::processes::start_application_processors(smp_status, interrupt_controller);
    serial::write_str("Scheduler: 2 preemptible kernel tasks online per active CPU\r\n");
    shell::run(summary, hhdm_offset, &mut display, &mut mouse)
}
