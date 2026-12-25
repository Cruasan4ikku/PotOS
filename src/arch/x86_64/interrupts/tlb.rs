use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use super::super::io::write_msr;
use crate::paging;
use crate::serial;

use super::{
    LOCAL_APIC_ACTIVE, LOCAL_APIC_VIRTUAL_BASE, LOCAL_APIC_X2APIC, X2APIC_ICR_MSR,
    disable_interrupts, halt, local_apic_read, local_apic_write, local_apic_write_mode,
    restore_interrupts,
};

const TLB_SHOOTDOWN_TIMEOUT_SPINS: usize = 100_000_000;

static TLB_SHOOTDOWN_LOCK: AtomicBool = AtomicBool::new(false);
static TLB_SHOOTDOWN_ACTIVE: AtomicBool = AtomicBool::new(false);
static TLB_SHOOTDOWN_ADDRESS: AtomicU64 = AtomicU64::new(0);
static TLB_SHOOTDOWN_FULL: AtomicBool = AtomicBool::new(false);
static TLB_SHOOTDOWN_ACKS: AtomicU64 = AtomicU64::new(0);
static TLB_SHOOTDOWN_REQUESTS: AtomicU64 = AtomicU64::new(0);
static TLB_SHOOTDOWN_HANDLED: AtomicU64 = AtomicU64::new(0);

pub(super) const TLB_SHOOTDOWN_VECTOR: u8 = 49;
pub(super) fn tlb_shootdown(address: u64, full: bool) {
    if !LOCAL_APIC_ACTIVE.load(Ordering::Acquire) {
        return;
    }

    let mut interrupts_enabled = disable_interrupts();
    while TLB_SHOOTDOWN_LOCK.swap(true, Ordering::Acquire) {
        restore_interrupts(interrupts_enabled);
        core::hint::spin_loop();
        interrupts_enabled = disable_interrupts();
    }

    let cpu_index = crate::smp::current_cpu_index();
    let own_cpu = 1u64 << cpu_index;
    let targets = crate::smp::active_scheduler_mask() & !own_cpu;
    if targets != 0 {
        TLB_SHOOTDOWN_REQUESTS.fetch_add(1, Ordering::Relaxed);
        TLB_SHOOTDOWN_ADDRESS.store(address, Ordering::Relaxed);
        TLB_SHOOTDOWN_FULL.store(full, Ordering::Relaxed);
        TLB_SHOOTDOWN_ACKS.store(0, Ordering::Relaxed);
        TLB_SHOOTDOWN_ACTIVE.store(true, Ordering::Release);

        send_tlb_shootdown_ipi(
            LOCAL_APIC_VIRTUAL_BASE.load(Ordering::Relaxed),
            LOCAL_APIC_X2APIC.load(Ordering::Relaxed),
        );
        let mut spins = 0;
        while TLB_SHOOTDOWN_ACKS.load(Ordering::Acquire) & targets != targets {
            if spins >= TLB_SHOOTDOWN_TIMEOUT_SPINS {
                serial::write_str(
                    "Paging: TLB shootdown timed out; refusing unsafe frame reuse\r\n",
                );
                halt();
            }
            core::hint::spin_loop();
            spins += 1;
        }
        TLB_SHOOTDOWN_ACTIVE.store(false, Ordering::Release);
    }

    TLB_SHOOTDOWN_LOCK.store(false, Ordering::Release);
    restore_interrupts(interrupts_enabled);
}

fn send_tlb_shootdown_ipi(local_apic: u64, x2apic: bool) {
    let command = (3 << 18) | u32::from(TLB_SHOOTDOWN_VECTOR);
    if x2apic {
        write_msr(X2APIC_ICR_MSR, u64::from(command));
    } else {
        unsafe {
            while local_apic_read(local_apic, 0x300) & (1 << 12) != 0 {
                core::hint::spin_loop();
            }
            local_apic_write(local_apic, 0x310, 0);
            local_apic_write(local_apic, 0x300, command);
        }
    }
}

pub(super) fn handle_ipi() {
    let active = TLB_SHOOTDOWN_ACTIVE.load(Ordering::Acquire);
    if active {
        if TLB_SHOOTDOWN_FULL.load(Ordering::Relaxed) {
            paging::invalidate_local_all();
        } else {
            paging::invalidate_local_translation(TLB_SHOOTDOWN_ADDRESS.load(Ordering::Relaxed));
        }
    }

    let local_apic = LOCAL_APIC_VIRTUAL_BASE.load(Ordering::Relaxed);
    let x2apic = LOCAL_APIC_X2APIC.load(Ordering::Relaxed);
    unsafe {
        local_apic_write_mode(local_apic, x2apic, 0xB0, 0);
    }
    if active {
        let cpu_index = crate::smp::current_cpu_index();
        TLB_SHOOTDOWN_ACKS.fetch_or(1u64 << cpu_index, Ordering::Release);
        TLB_SHOOTDOWN_HANDLED.fetch_add(1, Ordering::Relaxed);
    }
}
pub(super) fn counts() -> (u64, u64) {
    (
        TLB_SHOOTDOWN_REQUESTS.load(Ordering::Acquire),
        TLB_SHOOTDOWN_HANDLED.load(Ordering::Acquire),
    )
}
