#![no_std]
#![no_main]

use core::arch::asm;
use core::panic::PanicInfo;
use os_abi::{error as abi_error, syscall as abi_syscall};

const INVALID_USER_POINTER: u64 = 0x0000_7FFF_FFFF_F000;
const USER_FAULT: i64 = abi_error::FAULT;

static mut INITIALIZED_DATA: u64 = 0x1234_5678_9ABC_DEF0;
static mut ZERO_INITIALIZED_DATA: u64 = 0;

#[unsafe(no_mangle)]
pub extern "C" fn _start(argument_count: usize, argument_vector: *const *const u8) -> ! {
    unsafe {
        if core::ptr::addr_of!(INITIALIZED_DATA).read_volatile() != 0x1234_5678_9ABC_DEF0
            || core::ptr::addr_of!(ZERO_INITIALIZED_DATA).read_volatile() != 0
        {
            exit(3);
        }
        core::ptr::addr_of_mut!(ZERO_INITIALIZED_DATA).write_volatile(0xA5A5_5A5A);
        if core::ptr::addr_of!(ZERO_INITIALIZED_DATA).read_volatile() != 0xA5A5_5A5A {
            exit(4);
        }
    }

    if syscall_write(INVALID_USER_POINTER, 1) != USER_FAULT {
        exit(1);
    }

    let message = b"ELF program: hello from initramfs\r\n";
    if syscall_write(message.as_ptr() as u64, message.len() as u64) != message.len() as i64 {
        exit(2);
    }

    if argument_count > 1 {
        let mut output = [0; 256];
        let prefix = b"ELF arguments: ";
        output[..prefix.len()].copy_from_slice(prefix);
        let mut length = prefix.len();
        for index in 1..argument_count {
            if index != 1 {
                if length + 3 >= output.len() {
                    exit(8);
                }
                output[length] = b' ';
                length += 1;
                output[length] = b'|';
                output[length + 1] = b' ';
                length += 2;
            }
            let argument = unsafe { argument_vector.add(index).read() };
            let mut argument_length = 0;
            while argument_length < 128 {
                let byte = unsafe { argument.add(argument_length).read() };
                if byte == 0 {
                    break;
                }
                if length + 2 >= output.len() {
                    exit(8);
                }
                output[length] = byte;
                length += 1;
                argument_length += 1;
            }
        }
        output[length] = b'\r';
        output[length + 1] = b'\n';
        length += 2;
        if syscall_write(output.as_ptr() as u64, length as u64) != length as i64 {
            exit(7);
        }
    }

    if syscall_sleep(0) != 0 || syscall_sleep(5) != 0 {
        exit(5);
    }

    let resumed_message = b"ELF program: resumed after sleep\r\n";
    if syscall_write(
        resumed_message.as_ptr() as u64,
        resumed_message.len() as u64,
    ) != resumed_message.len() as i64
    {
        exit(6);
    }

    unsafe {
        asm!(
            "int 0x80",
            inlateout("rax") abi_syscall::YIELD => _,
            options(nostack)
        );
    }
    exit(0)
}

fn syscall_write(address: u64, length: u64) -> i64 {
    let result: u64;
    unsafe {
        asm!(
            "int 0x80",
            inlateout("rax") abi_syscall::WRITE => result,
            in("rdi") address,
            in("rsi") length,
            options(nostack)
        );
    }
    result as i64
}

fn syscall_sleep(ticks: u64) -> i64 {
    let result: u64;
    unsafe {
        asm!(
            "int 0x80",
            inlateout("rax") abi_syscall::SLEEP => result,
            in("rdi") ticks,
            options(nostack)
        );
    }
    result as i64
}

fn exit(status: u64) -> ! {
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
    exit(1)
}
