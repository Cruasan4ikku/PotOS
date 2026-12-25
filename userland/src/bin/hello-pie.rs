#![no_std]
#![no_main]

use core::arch::asm;
use core::panic::PanicInfo;
use os_abi::syscall as abi_syscall;

static MESSAGE: &[u8] = b"ELF program: PIE load and relative relocation passed\r\n";

#[unsafe(no_mangle)]
pub extern "C" fn _start() -> ! {
    let message = unsafe { core::ptr::addr_of!(MESSAGE).read_volatile() };
    let result: u64;
    unsafe {
        asm!(
            "int 0x80",
            inlateout("rax") abi_syscall::WRITE => result,
            in("rdi") message.as_ptr() as u64,
            in("rsi") message.len() as u64,
            options(nostack)
        );
    }
    let status = if result == message.len() as u64 { 0 } else { 1 };
    unsafe {
        asm!(
            "int 0x80",
            in("rax") abi_syscall::EXIT,
            in("rdi") status,
            options(noreturn, nostack)
        );
    }
}

#[panic_handler]
fn panic(_info: &PanicInfo<'_>) -> ! {
    unsafe {
        asm!(
            "int 0x80",
            in("rax") abi_syscall::EXIT,
            in("rdi") 1u64,
            options(noreturn, nostack)
        );
    }
}
