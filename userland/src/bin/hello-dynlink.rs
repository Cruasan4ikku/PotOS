#![no_std]
#![no_main]

use core::arch::asm;
use core::panic::PanicInfo;
use os_abi::syscall as abi_syscall;

unsafe extern "C" {
    fn dynamic_checksum(data: *const u8, length: usize) -> u64;
    static DYNAMIC_MAGIC: u64;
}

static INPUT: [u8; 10] = *b"loader-v1!";

#[unsafe(no_mangle)]
pub extern "C" fn _start() -> ! {
    let magic: u64;
    unsafe {
        let address = core::ptr::addr_of!(DYNAMIC_MAGIC);
        asm!(
            "mov {value}, qword ptr [{address}]",
            value = out(reg) magic,
            address = in(reg) address,
            options(nostack, readonly, preserves_flags)
        );
    }
    let checksum = unsafe { dynamic_checksum(INPUT.as_ptr(), INPUT.len()) };
    let message = b"ELF program: bounded dynamic library relocation passed\r\n";
    let status = if magic == 0xD1A6_0000_5A17_0001 && checksum != 0 {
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
        u64::from(result != message.len() as u64)
    } else {
        1
    };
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
