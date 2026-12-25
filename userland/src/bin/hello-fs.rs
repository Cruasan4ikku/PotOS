#![no_std]
#![no_main]

use core::arch::asm;
use core::panic::PanicInfo;
use hello_user::syscall;
use os_abi::{error as abi_error, syscall as abi_syscall};

const FILE_PATH: &str = "RING3.TXT";
const FILE_CONTENTS: &[u8] = b"hello from Ring 3";
const STREAM_FILE_PATH: &str = "APPS/STREAM.BIN";
const STREAM_FILE_SIZE: usize = 5000;
const INVALID_USER_POINTER: u64 = 0x0000_7FFF_FFFF_F000;

#[unsafe(no_mangle)]
pub extern "C" fn _start() -> ! {
    if syscall::abi_version().ok() != Some(os_abi::ABI_VERSION) {
        exit(21);
    }

    let mut output = [0; 64];
    if syscall::read_file("MISSING.TXT", &mut output) != Err(syscall::FileError::NotFound) {
        exit(7);
    }

    if syscall_read_raw(
        INVALID_USER_POINTER,
        1,
        output.as_mut_ptr() as u64,
        output.len() as u64,
    ) != abi_error::FAULT
    {
        exit(1);
    }

    if syscall::write_file(FILE_PATH, FILE_CONTENTS).is_err() {
        exit(2);
    }

    let mut short_output = [0; 2];
    if syscall::read_file(FILE_PATH, &mut short_output) != Err(syscall::FileError::BufferTooSmall) {
        exit(8);
    }

    if syscall_read_raw(
        FILE_PATH.as_ptr() as u64,
        FILE_PATH.len() as u64,
        INVALID_USER_POINTER,
        4096,
    ) != abi_error::FAULT
    {
        exit(3);
    }

    if syscall_read_raw(
        FILE_PATH.as_ptr() as u64,
        FILE_PATH.len() as u64,
        FILE_PATH.as_ptr() as u64,
        4096,
    ) != abi_error::FAULT
    {
        exit(9);
    }

    if syscall_write_raw(
        FILE_PATH.as_ptr() as u64,
        FILE_PATH.len() as u64,
        INVALID_USER_POINTER,
        1,
    ) != abi_error::FAULT
    {
        exit(4);
    }

    if syscall_descriptor_raw(
        abi_syscall::FILE_READ_HANDLE,
        0,
        output.as_mut_ptr() as u64,
        output.len() as u64,
    ) != abi_error::BAD_DESCRIPTOR
    {
        exit(17);
    }

    match syscall::read_file(FILE_PATH, &mut output) {
        Ok(length) if &output[..length] == FILE_CONTENTS => {}
        _ => exit(5),
    }

    if syscall::create_directory("APPS").is_err() {
        exit(19);
    }
    if syscall::create_directory("APPS").err() != Some(syscall::FileError::AlreadyExists) {
        exit(20);
    }

    let mut file = match syscall::File::create(STREAM_FILE_PATH) {
        Ok(file) => file,
        Err(_) => exit(10),
    };
    let mut offset = 0;
    let mut write_buffer = [0; 1000];
    while offset < STREAM_FILE_SIZE {
        let length = write_buffer.len().min(STREAM_FILE_SIZE - offset);
        for (index, byte) in write_buffer[..length].iter_mut().enumerate() {
            *byte = stream_byte(offset + index);
        }
        let mut written = 0;
        while written < length {
            match file.write(&write_buffer[written..length]) {
                Ok(0) | Err(_) => exit(11),
                Ok(count) => written += count,
            }
        }
        offset += length;
    }
    if file.close().is_err() {
        exit(12);
    }

    let mut file = match syscall::File::open(STREAM_FILE_PATH) {
        Ok(file) => file,
        Err(_) => exit(13),
    };
    let mut read_buffer = [0; 377];
    let mut offset = 0;
    while offset < STREAM_FILE_SIZE {
        let count = match file.read(&mut read_buffer) {
            Ok(0) | Err(_) => exit(14),
            Ok(count) => count,
        };
        for (index, byte) in read_buffer[..count].iter().enumerate() {
            if *byte != stream_byte(offset + index) {
                exit(15);
            }
        }
        offset += count;
    }
    if file.read(&mut read_buffer) != Ok(0) || file.close().is_err() {
        exit(16);
    }

    let _exit_handle = match syscall::File::create("EXIT.TMP") {
        Ok(file) => file,
        Err(_) => exit(18),
    };

    let message = b"Ring 3: persistent file and streaming I/O passed\r\n";
    if syscall_write(message.as_ptr() as u64, message.len() as u64) != message.len() as i64 {
        exit(6);
    }
    exit(0)
}

fn stream_byte(index: usize) -> u8 {
    (index as u8).wrapping_mul(19).wrapping_add(7)
}

fn syscall_read_raw(name: u64, name_length: u64, output: u64, output_capacity: u64) -> i64 {
    invoke_file_syscall(
        abi_syscall::FILE_READ,
        name,
        name_length,
        output,
        output_capacity,
    )
}

fn syscall_write_raw(name: u64, name_length: u64, contents: u64, contents_length: u64) -> i64 {
    invoke_file_syscall(
        abi_syscall::FILE_WRITE,
        name,
        name_length,
        contents,
        contents_length,
    )
}

fn invoke_file_syscall(number: u64, rdi: u64, rsi: u64, rdx: u64, rcx: u64) -> i64 {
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

fn syscall_descriptor_raw(number: u64, descriptor: u64, buffer: u64, length: u64) -> i64 {
    let result: u64;
    unsafe {
        asm!(
            "int 0x80",
            inlateout("rax") number => result,
            in("rdi") descriptor,
            in("rsi") buffer,
            in("rdx") length,
            options(nostack)
        );
    }
    result as i64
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
