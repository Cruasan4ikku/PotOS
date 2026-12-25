use core::sync::atomic::Ordering;

use super::super::io::{halt, inb, outb, write_msr};
use super::super::syscall;
use super::{
    APIC_SPURIOUS_VECTOR, LOCAL_APIC_ACTIVE, LOCAL_APIC_VIRTUAL_BASE, LOCAL_APIC_X2APIC,
    TIMER_TICKS, TLB_SHOOTDOWN_VECTOR, X2APIC_ICR_MSR, local_apic_read, local_apic_write,
    local_apic_write_mode, tlb,
};
use crate::{keyboard, mouse, serial};

const SMP_TICK_VECTOR: u8 = 48;

#[unsafe(no_mangle)]
extern "C" fn interrupt_handler(vector: u64, saved_registers: *mut u64) -> u64 {
    if vector == 128 {
        return syscall::handle_user_syscall(saved_registers);
    }
    if vector == u64::from(APIC_SPURIOUS_VECTOR) {
        return 0;
    }

    match vector {
        32 => {
            TIMER_TICKS.fetch_add(1, Ordering::Relaxed);
        }
        33 => keyboard::handle_interrupt(),
        36 => serial::handle_interrupt(),
        44 => mouse::handle_interrupt(),
        48 => {}
        _ => {}
    }

    if vector == u64::from(SMP_TICK_VECTOR) {
        if !LOCAL_APIC_ACTIVE.load(Ordering::Acquire) {
            halt();
        }
        let local_apic = LOCAL_APIC_VIRTUAL_BASE.load(Ordering::Relaxed);
        let x2apic = LOCAL_APIC_X2APIC.load(Ordering::Relaxed);
        unsafe {
            local_apic_write_mode(local_apic, x2apic, 0xB0, 0);
        }
        crate::scheduler::on_timer_tick();
        return 0;
    }
    if vector == u64::from(TLB_SHOOTDOWN_VECTOR) {
        tlb::handle_ipi();
        return 0;
    }

    if (32..48).contains(&vector) {
        if LOCAL_APIC_ACTIVE.load(Ordering::Acquire) {
            let local_apic = LOCAL_APIC_VIRTUAL_BASE.load(Ordering::Relaxed);
            let x2apic = LOCAL_APIC_X2APIC.load(Ordering::Relaxed);
            unsafe {
                local_apic_write_mode(local_apic, x2apic, 0xB0, 0);
            }
            if vector == 32 {
                send_scheduler_tick_ipi(local_apic, x2apic);
            }
        } else {
            let irq = vector - 32;
            if is_spurious_irq(irq) {
                return 0;
            }
            unsafe {
                if irq >= 8 {
                    outb(0xA0, 0x20);
                }
                outb(0x20, 0x20);
            }
        }
        if vector == 32 {
            crate::scheduler::on_timer_tick();
        }
    }
    0
}

fn send_scheduler_tick_ipi(local_apic: u64, x2apic: bool) {
    if crate::smp::scheduler_cpu_count() <= 1 {
        return;
    }

    let command = (3 << 18) | u32::from(SMP_TICK_VECTOR);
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

fn is_spurious_irq(irq: u64) -> bool {
    let command_port = match irq {
        7 => 0x20,
        15 => 0xA0,
        _ => return false,
    };

    unsafe {
        outb(command_port, 0x0B);
        if inb(command_port) & 0x80 != 0 {
            return false;
        }
        if irq == 15 {
            outb(0x20, 0x20);
        }
    }
    true
}
