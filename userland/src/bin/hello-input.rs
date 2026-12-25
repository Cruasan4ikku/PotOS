#![no_std]
#![no_main]

use core::arch::asm;
use core::panic::PanicInfo;
use hello_user::syscall::{FileError, Input};
use os_abi::{INPUT_EVENT_KEY_DOWN, INPUT_EVENT_KEY_UP, syscall as abi_syscall};

#[unsafe(no_mangle)]
pub extern "C" fn _start() -> ! {
    let mut input = match Input::open() {
        Ok(input) => input,
        Err(_) => exit(1),
    };
    if !matches!(Input::open(), Err(FileError::Busy)) || input.try_read_event() != Ok(None) {
        exit(6);
    }
    write(b"Ring 3: input service ready\r\n");

    let mut key_down_seen = false;
    let mut key_up_seen = false;
    while !key_up_seen {
        match input.try_read_event() {
            Ok(Some(event))
                if event.kind == INPUT_EVENT_KEY_DOWN && event.code == u32::from(b'k') =>
            {
                key_down_seen = true;
            }
            Ok(Some(event))
                if event.kind == INPUT_EVENT_KEY_UP && event.code == u32::from(b'k') =>
            {
                if !key_down_seen {
                    exit(7);
                }
                key_up_seen = true;
            }
            Ok(Some(_)) => {}
            Ok(None) => sleep(1),
            Err(_) => exit(2),
        }
    }
    if !key_down_seen {
        exit(8);
    }

    if input.close().is_err() {
        exit(3);
    }
    write(b"Ring 3: key down/up delivery passed\r\n");
    exit(0)
}

fn write(message: &[u8]) {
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
    if result as i64 != message.len() as i64 {
        exit(4);
    }
}

fn sleep(ticks: u64) {
    let result: u64;
    unsafe {
        asm!(
            "int 0x80",
            inlateout("rax") abi_syscall::SLEEP => result,
            in("rdi") ticks,
            options(nostack)
        );
    }
    if result != 0 {
        exit(5);
    }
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
    exit(255)
}
