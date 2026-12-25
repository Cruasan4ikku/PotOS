#![no_std]
#![no_main]

use core::arch::asm;
use core::panic::PanicInfo;
use hello_user::doom::DoomPlatform;
use hello_user::syscall::FileError;
use os_abi::syscall as abi_syscall;

const FRAME: [u8; 64 * 64] = [7; 64 * 64];

#[unsafe(no_mangle)]
pub extern "C" fn _start() -> ! {
    let result = run();
    match result {
        Ok(()) => {
            write(b"Ring 3: Doom graphics/input/timing backend passed\r\n");
            exit(0);
        }
        Err(status) => exit(status),
    }
}

fn run() -> Result<(), u64> {
    let mut platform = DoomPlatform::open(64, 64).map_err(|_| 1u64)?;
    platform.poll_event().map_err(|_| 2u64)?;
    let mut palette = [0u32; 256];
    palette[7] = 0x00102030;
    if platform.present_paletted_frame(&FRAME[..FRAME.len() - 1], &palette)
        != Err(FileError::InvalidArgument)
    {
        return Err(3);
    }
    if platform.present_paletted_frame(&FRAME, &palette[..255]) != Err(FileError::InvalidArgument) {
        return Err(4);
    }
    platform
        .present_paletted_frame(&FRAME, &palette)
        .map_err(|_| 5u64)?;

    let before = DoomPlatform::clock_ticks().map_err(|_| 6u64)?;
    DoomPlatform::sleep_ticks(2).map_err(|_| 7u64)?;
    let after = DoomPlatform::clock_ticks().map_err(|_| 8u64)?;
    if after <= before {
        return Err(9);
    }
    platform.close().map_err(|_| 10u64)?;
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
        exit(11);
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
