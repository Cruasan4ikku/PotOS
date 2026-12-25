use core::arch::asm;
use core::hint::spin_loop;
use core::sync::atomic::{AtomicU8, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use limine::mp::Cpu;
use limine::response::MpResponse;

pub const MAX_CPU_COUNT: usize = 64;
const NO_SCHEDULER_SLOT: u64 = u64::MAX;
const AP_GATE_WAIT: u8 = 0;
const AP_GATE_RUN: u8 = 1;
const AP_GATE_PARK: u8 = 2;
const STARTUP_SPINS: usize = 100_000_000;

static APPLICATION_PROCESSORS_ONLINE: AtomicU64 = AtomicU64::new(0);
static APPLICATION_PROCESSORS_PARKED: AtomicU64 = AtomicU64::new(0);
static APPLICATION_PROCESSORS_SCHEDULING: AtomicU64 = AtomicU64::new(0);
static SCHEDULER_CPU_COUNT: AtomicUsize = AtomicUsize::new(1);
static SCHEDULER_ONLINE_MASK: AtomicU64 = AtomicU64::new(0);
static AP_START_GATE: AtomicU8 = AtomicU8::new(AP_GATE_WAIT);
static CPU_APIC_IDS: [AtomicU32; MAX_CPU_COUNT] =
    [const { AtomicU32::new(u32::MAX) }; MAX_CPU_COUNT];

unsafe extern "C" {
    fn ap_entry_trampoline(cpu: &Cpu) -> !;
}

core::arch::global_asm!(
    ".global ap_entry_trampoline",
    "ap_entry_trampoline:",
    "cli",
    "and rsp, -16",
    "call {entry}",
    "2:",
    "hlt",
    "jmp 2b",
    entry = sym application_processor_entry,
);

#[derive(Clone, Copy)]
pub struct Status {
    pub total_cpus: usize,
    pub online_cpus: usize,
    pub parked_cpus: usize,
    pub schedulable_cpus: usize,
}

#[derive(Clone, Copy)]
pub enum Error {
    EmptyCpuList,
    BootProcessorMissing,
}

pub fn start(response: &MpResponse) -> Result<Status, Error> {
    let cpus = response.cpus();
    if cpus.is_empty() {
        return Err(Error::EmptyCpuList);
    }

    let bsp_lapic_id = response.bsp_lapic_id();
    if !cpus.iter().any(|cpu| cpu.lapic_id == bsp_lapic_id) {
        return Err(Error::BootProcessorMissing);
    }

    crate::serial::write_str("SMP: issuing AP startup requests\r\n");
    APPLICATION_PROCESSORS_ONLINE.store(0, Ordering::Relaxed);
    APPLICATION_PROCESSORS_PARKED.store(0, Ordering::Relaxed);
    APPLICATION_PROCESSORS_SCHEDULING.store(0, Ordering::Relaxed);
    SCHEDULER_ONLINE_MASK.store(0, Ordering::Relaxed);
    AP_START_GATE.store(AP_GATE_WAIT, Ordering::Relaxed);
    CPU_APIC_IDS[0].store(bsp_lapic_id, Ordering::Relaxed);
    let mut next_scheduler_slot = 1;
    for cpu in cpus {
        if cpu.lapic_id != bsp_lapic_id {
            let scheduler_slot = if next_scheduler_slot < MAX_CPU_COUNT {
                let slot = next_scheduler_slot;
                next_scheduler_slot += 1;
                CPU_APIC_IDS[slot].store(cpu.lapic_id, Ordering::Relaxed);
                slot as u64
            } else {
                NO_SCHEDULER_SLOT
            };
            cpu.extra.store(scheduler_slot, Ordering::Release);
            cpu.goto_address.write(ap_entry_trampoline);
        }
    }
    let expected_online_aps = next_scheduler_slot - 1;
    let expected_parked_aps = cpus.len() - 1 - expected_online_aps;

    crate::serial::write_str("SMP: AP startup requests sent\r\n");
    for _ in 0..STARTUP_SPINS {
        if APPLICATION_PROCESSORS_ONLINE.load(Ordering::Acquire) >= expected_online_aps as u64
            && APPLICATION_PROCESSORS_PARKED.load(Ordering::Acquire) >= expected_parked_aps as u64
        {
            break;
        }
        spin_loop();
    }

    let online_cpus = 1 + APPLICATION_PROCESSORS_ONLINE.load(Ordering::Acquire) as usize;
    let parked_cpus = APPLICATION_PROCESSORS_PARKED.load(Ordering::Acquire) as usize;
    let all_processors_accounted = online_cpus + parked_cpus == cpus.len();
    let schedulable_cpus = if all_processors_accounted {
        online_cpus
    } else {
        SCHEDULER_CPU_COUNT.store(1, Ordering::Release);
        AP_START_GATE.store(AP_GATE_PARK, Ordering::Release);
        1
    };
    if all_processors_accounted {
        SCHEDULER_CPU_COUNT.store(schedulable_cpus, Ordering::Release);
    }

    Ok(Status {
        total_cpus: cpus.len(),
        online_cpus,
        parked_cpus,
        schedulable_cpus,
    })
}

pub fn use_bsp_only() {
    SCHEDULER_CPU_COUNT.store(1, Ordering::Release);
    AP_START_GATE.store(AP_GATE_PARK, Ordering::Release);
}

pub fn release_application_processors(run_scheduler: bool) {
    if run_scheduler {
        AP_START_GATE.store(AP_GATE_RUN, Ordering::Release);
    } else {
        use_bsp_only();
    }
}

pub fn wait_for_application_processors() -> usize {
    let expected = SCHEDULER_CPU_COUNT
        .load(Ordering::Acquire)
        .saturating_sub(1);
    for _ in 0..STARTUP_SPINS {
        if APPLICATION_PROCESSORS_SCHEDULING.load(Ordering::Acquire) as usize >= expected {
            break;
        }
        spin_loop();
    }
    1 + APPLICATION_PROCESSORS_SCHEDULING.load(Ordering::Acquire) as usize
}

pub fn scheduler_cpu_count() -> usize {
    SCHEDULER_CPU_COUNT.load(Ordering::Acquire)
}

pub fn active_scheduler_mask() -> u64 {
    SCHEDULER_ONLINE_MASK.load(Ordering::Acquire)
}

pub fn mark_scheduler_online(cpu_index: usize) -> bool {
    if cpu_index >= MAX_CPU_COUNT {
        return false;
    }
    SCHEDULER_ONLINE_MASK.fetch_or(1u64 << cpu_index, Ordering::Release);
    true
}

pub fn current_cpu_index() -> usize {
    if scheduler_cpu_count() == 1 {
        return 0;
    }

    let Some(local_apic_id) = crate::arch::x86_64::current_local_apic_id() else {
        crate::arch::x86_64::halt();
    };
    for (index, apic_id) in CPU_APIC_IDS.iter().take(scheduler_cpu_count()).enumerate() {
        if apic_id.load(Ordering::Acquire) == local_apic_id {
            return index;
        }
    }

    crate::arch::x86_64::halt();
}

unsafe extern "C" fn application_processor_entry(cpu: &Cpu) -> ! {
    crate::arch::x86_64::initialize_fpu_on_current_cpu();
    let scheduler_slot = cpu.extra.load(Ordering::Acquire);
    if scheduler_slot == NO_SCHEDULER_SLOT {
        APPLICATION_PROCESSORS_PARKED.fetch_add(1, Ordering::Release);
        loop {
            unsafe {
                asm!("cli; hlt", options(nomem, nostack));
            }
        }
    }
    if crate::arch::x86_64::initialize_descriptor_tables(scheduler_slot as usize).is_err() {
        crate::arch::x86_64::halt();
    }
    crate::arch::x86_64::load_idt_on_current_cpu();
    APPLICATION_PROCESSORS_ONLINE.fetch_add(1, Ordering::Release);

    loop {
        match AP_START_GATE.load(Ordering::Acquire) {
            AP_GATE_WAIT => spin_loop(),
            AP_GATE_PARK => crate::arch::x86_64::halt(),
            AP_GATE_RUN => break,
            _ => crate::arch::x86_64::halt(),
        }
    }

    if !crate::arch::x86_64::initialize_secondary_local_apic() {
        crate::arch::x86_64::halt();
    }

    let bootstrap_stack_top =
        match crate::scheduler::allocate_guarded_bootstrap_stack(scheduler_slot as usize) {
            Ok(stack_top) => stack_top,
            Err(crate::scheduler::Error::StackRollbackFailed) => {
                crate::serial::write_str("SMP: AP guarded bootstrap-stack rollback failed\r\n");
                crate::arch::x86_64::halt();
            }
            Err(_) => {
                crate::serial::write_str("SMP: AP guarded bootstrap-stack allocation failed\r\n");
                crate::arch::x86_64::halt();
            }
        };
    unsafe {
        crate::arch::x86_64::switch_stack_and_call(
            bootstrap_stack_top,
            application_processor_after_stack_switch,
            scheduler_slot as usize,
        );
    }
}

extern "C" fn application_processor_after_stack_switch(scheduler_slot: usize) -> ! {
    if let Err(error) = crate::scheduler::initialize_cpu(scheduler_slot) {
        match error {
            crate::scheduler::Error::StackAllocationFailed => {
                crate::serial::write_str("SMP: AP guarded kernel-stack allocation failed\r\n");
            }
            crate::scheduler::Error::StackRollbackFailed => {
                crate::serial::write_str("SMP: AP guarded kernel-stack rollback failed\r\n");
            }
            _ => crate::serial::write_str("SMP: AP scheduler initialization failed\r\n"),
        }
        crate::arch::x86_64::halt();
    }
    crate::arch::x86_64::enable_interrupts();
    if !mark_scheduler_online(scheduler_slot as usize) {
        crate::arch::x86_64::halt();
    }
    APPLICATION_PROCESSORS_SCHEDULING.fetch_add(1, Ordering::Release);
    loop {
        unsafe {
            asm!("hlt", options(nomem, nostack));
        }
    }
}
