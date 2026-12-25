mod assembly;
mod descriptors;
mod exceptions;
mod interrupts;
mod io;
mod pci;
mod syscall;

pub use assembly::{enter_user_task, run_user_mode_test, switch_stack_and_call};
#[allow(unused_imports)]
pub use descriptors::DescriptorTableError;
pub use descriptors::{
    descriptor_cpu_count, initialize_descriptor_tables, initialize_fpu_on_current_cpu,
    kernel_entry_stack_updates, reset_kernel_entry_stack, set_kernel_entry_stack,
    use_guarded_tss_stacks,
};
pub use exceptions::{initialize_exceptions, load_idt_on_current_cpu};
pub use interrupts::{
    ApicError, InterruptController, current_local_apic_id, enable_interrupts,
    initialize_interrupts, initialize_secondary_local_apic, timer_ticks, tlb_shootdown_counts,
    wait_for_interrupt,
};
pub(crate) use interrupts::{disable_interrupts, restore_interrupts};
pub use io::halt;
pub use pci::{enumerate_pci_topology, read_pci_config_u32, write_pci_config_u32};
