use core::arch::global_asm;
use core::sync::atomic::{AtomicBool, Ordering};

pub(super) const KERNEL_CODE_SELECTOR: u16 = 0x08;
pub(super) const KERNEL_DATA_SELECTOR: u16 = 0x10;
pub(super) const USER_CODE_SELECTOR: u16 = 0x23;
pub(super) const USER_DATA_SELECTOR: u16 = 0x1B;
pub(super) const TSS_SELECTOR: u16 = 0x28;
pub(super) const PRIVILEGE_STACK_SIZE: usize = 16 * 1024;

pub(super) static USER_TEST_ACTIVE: AtomicBool = AtomicBool::new(false);
// Only the synchronous BSP boot probe and its kernel entry paths access these slots.
static mut USER_TEST_RETURN_RSP: u64 = 0;
pub(super) static mut USER_TEST_RESULT: u64 = 0;
unsafe extern "C" {
    fn switch_stack_and_call_asm(
        stack_top: usize,
        entry: extern "C" fn(usize) -> !,
        argument: usize,
    ) -> !;
    fn run_user_mode_test_asm(entry: u64, stack: u64) -> u64;
    fn enter_user_task_asm(entry: u64, stack: u64, argc: u64, argv: u64) -> !;
}

pub fn run_user_mode_test(entry: usize, stack: usize) -> bool {
    USER_TEST_ACTIVE.store(true, Ordering::Release);
    let result = unsafe { run_user_mode_test_asm(entry as u64, stack as u64) == 1 };
    USER_TEST_ACTIVE.store(false, Ordering::Release);
    result
}

pub fn enter_user_task(entry: usize, stack: usize, argc: usize, argv: usize) -> ! {
    unsafe { enter_user_task_asm(entry as u64, stack as u64, argc as u64, argv as u64) }
}

pub unsafe fn switch_stack_and_call(
    stack_top: usize,
    entry: extern "C" fn(usize) -> !,
    argument: usize,
) -> ! {
    unsafe { switch_stack_and_call_asm(stack_top, entry, argument) }
}

global_asm!(
    ".global switch_stack_and_call_asm",
    "switch_stack_and_call_asm:",
    "cli",
    "mov rsp, rdi",
    "and rsp, -16",
    "mov rdi, rdx",
    "call rsi",
    "ud2",
    r#"
.global enter_user_task_asm
enter_user_task_asm:
    mov r8, rdx
    mov r9, rcx
    mov ax, {user_data_selector}
    mov ds, ax
    mov es, ax
    push {user_data_selector}
    push rsi
    push 0x202
    push {user_code_selector}
    push rdi
    mov rdi, r8
    mov rsi, r9
    iretq

.global run_user_mode_test_asm
run_user_mode_test_asm:
    push rbp
    push rbx
    push r12
    push r13
    push r14
    push r15
    mov [rip + {return_rsp}], rsp
    mov qword ptr [rip + {result}], 0
    mov ax, {user_data_selector}
    mov ds, ax
    mov es, ax
    push {user_data_selector}
    push rsi
    push 2
    push {user_code_selector}
    push rdi
    iretq

.global user_test_exit_trampoline
user_test_exit_trampoline:
    mov ax, {kernel_data_selector}
    mov ss, ax
    mov rsp, [rip + {return_rsp}]
    mov rax, [rip + {result}]
    pop r15
    pop r14
    pop r13
    pop r12
    pop rbx
    pop rbp
    ret

.global load_gdt
load_gdt:
    lgdt [rdi]
    movzx esi, si
    push rsi
    lea rax, [rip + .Lreload_code_segment]
    push rax
    retfq
.Lreload_code_segment:
    mov ax, dx
    mov ds, ax
    mov es, ax
    mov ss, ax
    xor eax, eax
    mov fs, ax
    mov gs, ax
    ltr cx
    ret

# Normalize exception stacks to vector, error code, and CPU-pushed state.
.macro NO_ERROR name, vector
.global \name
\name:
    push 0
    push \vector
    jmp exception_common
.endm

.macro WITH_ERROR name, vector
.global \name
\name:
    push \vector
    jmp exception_common
.endm

NO_ERROR exception_stub_0, 0
NO_ERROR exception_stub_1, 1
NO_ERROR exception_stub_2, 2
NO_ERROR exception_stub_3, 3
NO_ERROR exception_stub_4, 4
NO_ERROR exception_stub_5, 5
NO_ERROR exception_stub_6, 6
NO_ERROR exception_stub_7, 7
WITH_ERROR exception_stub_8, 8
NO_ERROR exception_stub_9, 9
WITH_ERROR exception_stub_10, 10
WITH_ERROR exception_stub_11, 11
WITH_ERROR exception_stub_12, 12
WITH_ERROR exception_stub_13, 13
WITH_ERROR exception_stub_14, 14
NO_ERROR exception_stub_15, 15
NO_ERROR exception_stub_16, 16
WITH_ERROR exception_stub_17, 17
NO_ERROR exception_stub_18, 18
NO_ERROR exception_stub_19, 19
NO_ERROR exception_stub_20, 20
WITH_ERROR exception_stub_21, 21
NO_ERROR exception_stub_22, 22
NO_ERROR exception_stub_23, 23
NO_ERROR exception_stub_24, 24
NO_ERROR exception_stub_25, 25
NO_ERROR exception_stub_26, 26
NO_ERROR exception_stub_27, 27
NO_ERROR exception_stub_28, 28
WITH_ERROR exception_stub_29, 29
WITH_ERROR exception_stub_30, 30
NO_ERROR exception_stub_31, 31

.global exception_common
exception_common:
    cld
    push rax
    push rcx
    push rdx
    push rbx
    push rbp
    push rsi
    push rdi
    push r8
    push r9
    push r10
    push r11
    push r12
    push r13
    push r14
    push r15
    mov r12, rsp
    mov rdi, r12
    mov ax, {kernel_data_selector}
    mov ds, ax
    mov es, ax
    mov ss, ax
    sub rsp, 512
    and rsp, -16
    fxsave64 [rsp]
    call exception_handler
    fxrstor64 [rsp]
    test rax, rax
    jz .Lfatal_exception
    mov rsp, r12
    pop r15
    pop r14
    pop r13
    pop r12
    pop r11
    pop r10
    pop r9
    pop r8
    pop rdi
    pop rsi
    pop rbp
    pop rbx
    pop rdx
    pop rcx
    pop rax
    add rsp, 16
    jmp user_test_exit_trampoline
.Lfatal_exception:
    ud2

.macro IRQ vector
.global irq_stub_\vector
irq_stub_\vector:
    push \vector
    jmp irq_common
.endm

IRQ 32
IRQ 33
IRQ 34
IRQ 35
IRQ 36
IRQ 37
IRQ 38
IRQ 39
IRQ 40
IRQ 41
IRQ 42
IRQ 43
IRQ 44
IRQ 45
IRQ 46
IRQ 47
IRQ 48
IRQ 49
IRQ 128
IRQ 255

.global irq_common
irq_common:
    cld
    push rax
    push rcx
    push rdx
    push rbx
    push rbp
    push rsi
    push rdi
    push r8
    push r9
    push r10
    push r11
    push r12
    push r13
    push r14
    push r15
    mov r12, rsp
    mov rdi, [r12 + 120]
    mov rsi, r12
    mov ax, {kernel_data_selector}
    mov ds, ax
    mov es, ax
    mov ss, ax
    sub rsp, 512
    and rsp, -16
    fxsave64 [rsp]
    call interrupt_handler
    fxrstor64 [rsp]
    mov rsp, r12
    test rax, rax
    jnz user_test_exit_trampoline
    pop r15
    pop r14
    pop r13
    pop r12
    pop r11
    pop r10
    pop r9
    pop r8
    pop rdi
    pop rsi
    pop rbp
    pop rbx
    pop rdx
    pop rcx
    pop rax
    add rsp, 8
    iretq
"#,
    return_rsp = sym USER_TEST_RETURN_RSP,
    result = sym USER_TEST_RESULT,
    kernel_data_selector = const KERNEL_DATA_SELECTOR,
    user_code_selector = const USER_CODE_SELECTOR,
    user_data_selector = const USER_DATA_SELECTOR,
);
