use core::arch::asm;
use core::mem::size_of;
use core::sync::atomic::Ordering;

use crate::serial;

use super::assembly::{USER_TEST_ACTIVE, USER_TEST_RESULT};
use super::descriptors::DescriptorTablePointer;
use super::io::halt;

#[repr(C, packed)]
#[derive(Clone, Copy)]
struct IdtEntry {
    offset_low: u16,
    selector: u16,
    ist: u8,
    attributes: u8,
    offset_middle: u16,
    offset_high: u32,
    reserved: u32,
}

impl IdtEntry {
    const MISSING: Self = Self {
        offset_low: 0,
        selector: 0,
        ist: 0,
        attributes: 0,
        offset_middle: 0,
        offset_high: 0,
        reserved: 0,
    };

    const fn new(handler: u64, selector: u16, attributes: u8) -> Self {
        Self::new_with_ist(handler, selector, attributes, 0)
    }

    const fn new_with_ist(handler: u64, selector: u16, attributes: u8, ist: u8) -> Self {
        Self {
            offset_low: handler as u16,
            selector,
            ist: ist & 0x7,
            attributes,
            offset_middle: (handler >> 16) as u16,
            offset_high: (handler >> 32) as u32,
            reserved: 0,
        }
    }
}

#[repr(C)]
struct ExceptionFrame {
    r15: u64,
    r14: u64,
    r13: u64,
    r12: u64,
    r11: u64,
    r10: u64,
    r9: u64,
    r8: u64,
    rdi: u64,
    rsi: u64,
    rbp: u64,
    rbx: u64,
    rdx: u64,
    rcx: u64,
    rax: u64,
    vector: u64,
    error_code: u64,
    instruction_pointer: u64,
    code_segment: u64,
    flags: u64,
}

static mut IDT: [IdtEntry; 256] = [IdtEntry::MISSING; 256];
unsafe extern "C" {
    fn exception_stub_0();
    fn exception_stub_1();
    fn exception_stub_2();
    fn exception_stub_3();
    fn exception_stub_4();
    fn exception_stub_5();
    fn exception_stub_6();
    fn exception_stub_7();
    fn exception_stub_8();
    fn exception_stub_9();
    fn exception_stub_10();
    fn exception_stub_11();
    fn exception_stub_12();
    fn exception_stub_13();
    fn exception_stub_14();
    fn exception_stub_15();
    fn exception_stub_16();
    fn exception_stub_17();
    fn exception_stub_18();
    fn exception_stub_19();
    fn exception_stub_20();
    fn exception_stub_21();
    fn exception_stub_22();
    fn exception_stub_23();
    fn exception_stub_24();
    fn exception_stub_25();
    fn exception_stub_26();
    fn exception_stub_27();
    fn exception_stub_28();
    fn exception_stub_29();
    fn exception_stub_30();
    fn exception_stub_31();
    fn irq_stub_128();
}

pub fn initialize_exceptions() {
    let code_selector: u16;
    unsafe {
        asm!(
            "mov {0:x}, cs",
            out(reg) code_selector,
            options(nomem, nostack, preserves_flags)
        );
    }

    let exception_handlers: [unsafe extern "C" fn(); 32] = [
        exception_stub_0,
        exception_stub_1,
        exception_stub_2,
        exception_stub_3,
        exception_stub_4,
        exception_stub_5,
        exception_stub_6,
        exception_stub_7,
        exception_stub_8,
        exception_stub_9,
        exception_stub_10,
        exception_stub_11,
        exception_stub_12,
        exception_stub_13,
        exception_stub_14,
        exception_stub_15,
        exception_stub_16,
        exception_stub_17,
        exception_stub_18,
        exception_stub_19,
        exception_stub_20,
        exception_stub_21,
        exception_stub_22,
        exception_stub_23,
        exception_stub_24,
        exception_stub_25,
        exception_stub_26,
        exception_stub_27,
        exception_stub_28,
        exception_stub_29,
        exception_stub_30,
        exception_stub_31,
    ];
    unsafe {
        for (vector, handler) in exception_handlers.into_iter().enumerate() {
            if vector == 8 {
                install_gate_with_ist(vector, handler, code_selector, 1);
            } else {
                install_gate(vector, handler, code_selector);
            }
        }
        install_user_gate(128, irq_stub_128, code_selector);
    }

    load_idt_on_current_cpu();
}

pub fn load_idt_on_current_cpu() {
    let descriptor = DescriptorTablePointer {
        limit: (size_of::<[IdtEntry; 256]>() - 1) as u16,
        base: core::ptr::addr_of!(IDT) as u64,
    };
    unsafe {
        asm!(
            "lidt [{}]",
            in(reg) core::ptr::addr_of!(descriptor),
            options(nostack, preserves_flags)
        );
    }
}

pub(super) unsafe fn install_gate(
    vector: usize,
    handler: unsafe extern "C" fn(),
    code_selector: u16,
) {
    unsafe { install_gate_with_ist(vector, handler, code_selector, 0) }
}

pub(super) unsafe fn install_gate_with_ist(
    vector: usize,
    handler: unsafe extern "C" fn(),
    code_selector: u16,
    ist: u8,
) {
    let idt = core::ptr::addr_of_mut!(IDT).cast::<IdtEntry>();
    unsafe {
        idt.add(vector).write(IdtEntry::new_with_ist(
            handler as *const () as u64,
            code_selector,
            0x8E,
            ist,
        ));
    }
}

pub(super) unsafe fn install_user_gate(
    vector: usize,
    handler: unsafe extern "C" fn(),
    code_selector: u16,
) {
    let idt = core::ptr::addr_of_mut!(IDT).cast::<IdtEntry>();
    unsafe {
        idt.add(vector).write(IdtEntry::new(
            handler as *const () as u64,
            code_selector,
            0xEE,
        ));
    }
}

#[unsafe(no_mangle)]
extern "C" fn exception_handler(frame: *const ExceptionFrame) -> u64 {
    let frame = unsafe { &*frame };
    if frame.code_segment & 3 == 3 && USER_TEST_ACTIVE.load(Ordering::Acquire) {
        serial::write_str("Ring 3: contained user exception vector ");
        serial::write_decimal(frame.vector);
        serial::write_str("\r\n");
        unsafe {
            core::ptr::addr_of_mut!(USER_TEST_RESULT).write_volatile(0);
        }
        return 1;
    }

    if frame.code_segment & 3 == 3 && crate::scheduler::is_current_user_task() {
        serial::write_str("Process: contained user exception vector ");
        serial::write_decimal(frame.vector);
        serial::write_str(", error ");
        serial::write_hex(frame.error_code);
        serial::write_str(", RIP ");
        serial::write_hex(frame.instruction_pointer);
        serial::write_str("\r\n");
        crate::scheduler::exit_current_user_task(-1);
    }

    serial::write_str("CPU exception: vector ");
    serial::write_decimal(frame.vector);
    serial::write_str(", error ");
    serial::write_hex(frame.error_code);
    serial::write_str(", RIP ");
    serial::write_hex(frame.instruction_pointer);
    serial::write_str(", CS ");
    serial::write_hex(frame.code_segment);
    if frame.vector == 14 {
        let fault_address: u64;
        unsafe {
            asm!(
                "mov {}, cr2",
                out(reg) fault_address,
                options(nomem, nostack, preserves_flags)
            );
        }
        serial::write_str(", CR2 ");
        serial::write_hex(fault_address);
    }
    serial::write_str("\r\n");
    halt()
}
