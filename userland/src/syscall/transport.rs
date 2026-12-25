use core::arch::asm;

pub(super) fn invoke_file_syscall(number: u64, path: &str, buffer: *mut u8, length: usize) -> i64 {
    let result: u64;
    unsafe {
        asm!(
            "int 0x80",
            inlateout("rax") number => result,
            in("rdi") path.as_ptr() as u64,
            in("rsi") path.len() as u64,
            in("rdx") buffer as u64,
            in("rcx") length as u64,
            options(nostack)
        );
    }
    result as i64
}

pub(crate) fn invoke_descriptor_syscall(number: u64, rdi: u64, rsi: u64, rdx: usize) -> i64 {
    let result: u64;
    unsafe {
        asm!(
            "int 0x80",
            inlateout("rax") number => result,
            in("rdi") rdi,
            in("rsi") rsi,
            in("rdx") rdx as u64,
            options(nostack)
        );
    }
    result as i64
}

pub(super) fn invoke_three_argument_syscall(number: u64, rdi: u64, rsi: u64, rdx: u64) -> i64 {
    let result: u64;
    unsafe {
        asm!(
            "int 0x80",
            inlateout("rax") number => result,
            in("rdi") rdi,
            in("rsi") rsi,
            in("rdx") rdx,
            options(nostack)
        );
    }
    result as i64
}

pub(super) fn invoke_four_argument_syscall(
    number: u64,
    rdi: u64,
    rsi: u64,
    rdx: u64,
    rcx: u64,
) -> i64 {
    let result: u64;
    unsafe {
        asm!(
            "int 0x80",
            inlateout("rax") number => result,
            in("rdi") rdi,
            in("rsi") rsi,
            in("rdx") rdx,
            in("rcx") rcx,
            options(nostack)
        );
    }
    result as i64
}

pub(super) fn invoke_five_argument_syscall(
    number: u64,
    rdi: u64,
    rsi: u64,
    rdx: u64,
    rcx: u64,
    r8: u64,
) -> i64 {
    let result: u64;
    unsafe {
        asm!(
            "int 0x80",
            inlateout("rax") number => result,
            in("rdi") rdi,
            in("rsi") rsi,
            in("rdx") rdx,
            in("rcx") rcx,
            in("r8") r8,
            options(nostack)
        );
    }
    result as i64
}

pub(crate) fn invoke_single_argument_syscall(number: u64, argument: u64) -> i64 {
    let result: u64;
    unsafe {
        asm!(
            "int 0x80",
            inlateout("rax") number => result,
            in("rdi") argument,
            options(nostack)
        );
    }
    result as i64
}
