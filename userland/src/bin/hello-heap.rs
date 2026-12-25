#![no_std]
#![no_main]

extern crate alloc;

use alloc::alloc::{alloc, dealloc};
use alloc::vec::Vec;
use core::alloc::Layout;
use core::arch::asm;
use core::panic::PanicInfo;
use hello_user::syscall::user_heap_grow_page;
use os_abi::{USER_HEAP_MAX_PAGES, USER_HEAP_PAGE_SIZE, syscall as abi_syscall};

#[unsafe(no_mangle)]
pub extern "C" fn _start() -> ! {
    match run() {
        Ok(()) => {
            write(b"Ring 3: bounded user heap growth passed\r\n");
            exit(0);
        }
        Err(status) => {
            let message: &[u8] = match status {
                1 => b"Ring 3 heap test: first allocation failed\r\n",
                2 => b"Ring 3 heap test: Vec content check failed\r\n",
                3 => b"Ring 3 heap test: reuse allocation failed\r\n",
                4 => b"Ring 3 heap test: freed block was not reused\r\n",
                5 => b"Ring 3 heap test: invalid aligned layout\r\n",
                6 => b"Ring 3 heap test: alignment check failed\r\n",
                7 => b"Ring 3 heap test: invalid maximum layout\r\n",
                8 => b"Ring 3 heap test: oversized allocation was accepted\r\n",
                9 => b"Ring 3 heap test: first page growth failed\r\n",
                10 => b"Ring 3 heap test: second page growth failed\r\n",
                11 => b"Ring 3 heap test: heap pages are not contiguous\r\n",
                12 => b"Ring 3 heap test: new pages were not zeroed\r\n",
                _ => b"Ring 3 heap test: page write check failed\r\n",
            };
            write(message);
            exit(status);
        }
    }
}

fn run() -> Result<(), u64> {
    let mut values = Vec::new();
    values.try_reserve_exact(5000).map_err(|_| 1u64)?;
    let first_allocation = values.as_mut_ptr();
    for index in 0..5000 {
        values.push(index as u8);
    }
    if values.len() != 5000 || values[4999] != 4999u16 as u8 {
        return Err(2);
    }
    drop(values);

    let mut reused = Vec::new();
    reused.try_reserve_exact(5000).map_err(|_| 3u64)?;
    if reused.as_mut_ptr() != first_allocation {
        return Err(4);
    }
    drop(reused);

    let layout = Layout::from_size_align(37, 64).map_err(|_| 5u64)?;
    let aligned = unsafe { alloc(layout) };
    if aligned.is_null() || aligned as usize % 64 != 0 {
        return Err(6);
    }
    unsafe {
        dealloc(aligned, layout);
    }

    let maximum =
        Layout::from_size_align(USER_HEAP_MAX_PAGES * USER_HEAP_PAGE_SIZE, 1).map_err(|_| 7u64)?;
    let oversized = unsafe { alloc(maximum) };
    if !oversized.is_null() {
        write_hex(b"Ring 3 heap oversized pointer: ", oversized as usize);
        return Err(8);
    }

    let first = user_heap_grow_page().map_err(|_| 9u64)?;
    let second = user_heap_grow_page().map_err(|_| 10u64)?;
    if second as usize != first as usize + USER_HEAP_PAGE_SIZE {
        return Err(11);
    }

    unsafe {
        if core::ptr::read_volatile(first) != 0
            || core::ptr::read_volatile(first.add(USER_HEAP_PAGE_SIZE - 1)) != 0
            || core::ptr::read_volatile(second) != 0
        {
            return Err(12);
        }
        core::ptr::write_volatile(first, 0xA5);
        core::ptr::write_volatile(second.add(USER_HEAP_PAGE_SIZE - 1), 0x5A);
        if core::ptr::read_volatile(first) != 0xA5
            || core::ptr::read_volatile(second.add(USER_HEAP_PAGE_SIZE - 1)) != 0x5A
        {
            return Err(13);
        }
    }
    Ok(())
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
        exit(14);
    }
}

fn write_hex(prefix: &[u8], mut value: usize) {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut buffer = [b'0'; 16];
    for digit in buffer.iter_mut().rev() {
        *digit = DIGITS[value & 0xF];
        value >>= 4;
    }
    write(prefix);
    write(&buffer);
    write(b"\r\n");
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
