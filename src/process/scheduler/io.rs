use core::arch::asm;

pub(super) fn disable_interrupts() -> bool {
    let flags: u64;
    unsafe {
        asm!("pushfq", "pop {}", out(reg) flags, options(nomem, preserves_flags));
        asm!("cli", options(nomem, nostack));
    }
    flags & (1 << 9) != 0
}

pub(super) fn restore_interrupts(enabled: bool) {
    if enabled {
        unsafe {
            asm!("sti", options(nomem, nostack));
        }
    }
}

pub(super) fn read_cr3() -> u64 {
    let value: u64;
    unsafe {
        asm!("mov {}, cr3", out(reg) value, options(nomem, nostack, preserves_flags));
    }
    value
}

pub(super) fn write_cr3(root_frame: u64) {
    unsafe {
        asm!("mov cr3, {}", in(reg) root_frame, options(nostack, preserves_flags));
    }
}

core::arch::global_asm!(
    r#"
.global task_context_switch
task_context_switch:
    fxsave64 [rdx]
    push rbp
    push rbx
    push r12
    push r13
    push r14
    push r15
    mov [rdi], rsp
    mov rsp, rsi
    fxrstor64 [rcx]
    pop r15
    pop r14
    pop r13
    pop r12
    pop rbx
    pop rbp
    ret
"#
);
