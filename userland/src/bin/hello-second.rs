#![no_std]
#![no_main]

use core::arch::asm;
use core::panic::PanicInfo;
use hello_user::syscall::{Audio, FileError};
use os_abi::syscall as abi_syscall;

static mut INITIALIZED_DATA: u64 = 0xA1B2_C3D4_E5F6_0718;
static mut ZERO_INITIALIZED_DATA: u64 = 0;

#[unsafe(no_mangle)]
pub extern "C" fn _start() -> ! {
    unsafe {
        if core::ptr::addr_of!(INITIALIZED_DATA).read_volatile() != 0xA1B2_C3D4_E5F6_0718
            || core::ptr::addr_of!(ZERO_INITIALIZED_DATA).read_volatile() != 0
        {
            exit(1);
        }
        core::ptr::addr_of_mut!(ZERO_INITIALIZED_DATA).write_volatile(0x5A5A_A5A5);
    }

    let message = b"ELF program: second application from initramfs\r\n";
    if syscall_write(message.as_ptr() as u64, message.len() as u64) != message.len() as u64 {
        exit(2);
    }

    let mut audio = match Audio::open() {
        Ok(audio) => audio,
        Err(_) => exit(3),
    };
    let mut pcm = [0u8; 4_096];
    for frame in 0..1_024 {
        let phase = frame % 96;
        let sample: i16 = if phase < 48 { 10_000 } else { -10_000 };
        let sample = sample.to_le_bytes();
        let offset = frame * 4;
        pcm[offset..offset + 2].copy_from_slice(&sample);
        pcm[offset + 2..offset + 4].copy_from_slice(&sample);
    }
    if audio.write_pcm(&pcm) != Ok(pcm.len()) {
        exit(4);
    }
    sleep(12);
    if audio.close().is_err() {
        exit(5);
    }
    let _audio_1 = match Audio::open() {
        Ok(audio) => audio,
        Err(_) => exit(6),
    };
    let _audio_2 = match Audio::open() {
        Ok(audio) => audio,
        Err(_) => exit(7),
    };
    let _audio_3 = match Audio::open() {
        Ok(audio) => audio,
        Err(_) => exit(8),
    };
    let _audio_4 = match Audio::open() {
        Ok(audio) => audio,
        Err(_) => exit(9),
    };
    match Audio::open() {
        Err(FileError::TooManyOpenFiles) => {}
        Ok(_) => exit(10),
        Err(_) => exit(11),
    }

    let message = b"ELF program: Ring 3 audio write, handle limit, and cleanup setup passed\r\n";
    if syscall_write(message.as_ptr() as u64, message.len() as u64) != message.len() as u64 {
        exit(12);
    };

    unsafe {
        asm!(
            "int 0x80",
            inlateout("rax") abi_syscall::YIELD => _,
            options(nostack)
        );
    }
    exit(0)
}

fn sleep(ticks: u64) {
    unsafe {
        asm!(
            "int 0x80",
            inlateout("rax") abi_syscall::SLEEP => _,
            in("rdi") ticks,
            options(nostack)
        );
    }
}

fn syscall_write(address: u64, length: u64) -> u64 {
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
    result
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
