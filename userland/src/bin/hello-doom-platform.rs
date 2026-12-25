#![no_std]
#![no_main]

use core::arch::asm;
use core::panic::PanicInfo;
use hello_user::doom::{WadError, WadFile};
use hello_user::syscall::{File, FileError, clock_ticks, sleep_ticks};
use os_abi::syscall as abi_syscall;

const WAD_BYTES: [u8; 32] = [
    b'I', b'W', b'A', b'D', 1, 0, 0, 0, 16, 0, 0, 0, b'D', b'E', b'M', b'O', 12, 0, 0, 0, 4, 0, 0,
    0, b'T', b'E', b'S', b'T', 0, 0, 0, 0,
];
const TRUNCATED_WAD_BYTES: [u8; 4] = *b"IWAD";
const OUT_OF_RANGE_LUMP_WAD_BYTES: [u8; 28] = [
    b'I', b'W', b'A', b'D', 1, 0, 0, 0, 12, 0, 0, 0, 28, 0, 0, 0, 4, 0, 0, 0, b'T', b'E', b'S',
    b'T', 0, 0, 0, 0,
];

#[unsafe(no_mangle)]
pub extern "C" fn _start() -> ! {
    let result = run();
    match result {
        Ok(()) => {
            write(b"Ring 3: Doom WAD, seek, and clock platform passed\r\n");
            exit(0);
        }
        Err(status) => {
            let message = match status {
                22..=27 => b"Ring 3: file-size query test failed\r\n" as &[u8],
                28..=34 => b"Ring 3: truncated-WAD cleanup test failed\r\n",
                35..=42 => b"Ring 3: invalid-lump bounds test failed\r\n",
                _ => b"Ring 3: Doom platform smoke failed\r\n",
            };
            write(message);
            write_status(status);
            exit(status);
        }
    }
}

fn run() -> Result<(), u64> {
    let mut created = File::create("DOOM.WAD").map_err(|_| 1u64)?;
    if created.write(&WAD_BYTES).map_err(|_| 2u64)? != WAD_BYTES.len() {
        return Err(3);
    }
    if created.size().map_err(|_| 22u64)? != WAD_BYTES.len() as u64 {
        return Err(23);
    }
    created.close().map_err(|_| 4u64)?;

    let mut wad = WadFile::open("DOOM.WAD").map_err(|error| match error {
        WadError::File(_) => 5u64,
        _ => 6u64,
    })?;
    if wad.lump_count() != 1 {
        return Err(7);
    }
    let file = File::open("DOOM.WAD").map_err(|_| 24u64)?;
    if file.size().map_err(|_| 25u64)? != WAD_BYTES.len() as u64 {
        return Err(26);
    }
    file.close().map_err(|_| 27u64)?;

    let lump = wad.lump(0).map_err(|_| 8u64)?;
    if &lump.name()[..4] != b"TEST" || lump.size() != 4 {
        return Err(9);
    }

    let mut contents = [0; 8];
    if wad.read_lump(&lump, 0, &mut contents).map_err(|_| 10u64)? != 4 || &contents[..4] != b"DEMO"
    {
        return Err(11);
    }
    if wad.read_lump(&lump, 5, &mut contents) != Err(WadError::InvalidRange) {
        return Err(12);
    }
    wad.close().map_err(|_| 13u64)?;

    let mut file = File::open("DOOM.WAD").map_err(|_| 14u64)?;
    if file.seek(WAD_BYTES.len() as u64 + 1) != Err(FileError::InvalidArgument) {
        return Err(15);
    }
    file.close().map_err(|_| 16u64)?;

    let mut created = File::create("SHORT.WAD").map_err(|_| 28u64)?;
    if created.write(&TRUNCATED_WAD_BYTES).map_err(|_| 29u64)? != TRUNCATED_WAD_BYTES.len() {
        return Err(30);
    }
    created.close().map_err(|_| 31u64)?;
    for _ in 0..10 {
        match WadFile::open("SHORT.WAD") {
            Err(WadError::Truncated) => {}
            Err(_) => return Err(32),
            Ok(file) => {
                file.close().map_err(|_| 33u64)?;
                return Err(34);
            }
        }
    }

    let mut created = File::create("BADLUMP.WAD").map_err(|_| 35u64)?;
    if created
        .write(&OUT_OF_RANGE_LUMP_WAD_BYTES)
        .map_err(|_| 36u64)?
        != OUT_OF_RANGE_LUMP_WAD_BYTES.len()
    {
        return Err(37);
    }
    created.close().map_err(|_| 38u64)?;
    let mut wad = WadFile::open("BADLUMP.WAD").map_err(|_| 39u64)?;
    if wad.lump(0) != Err(WadError::InvalidRange) {
        wad.close().map_err(|_| 40u64)?;
        return Err(41);
    }
    wad.close().map_err(|_| 42u64)?;

    let before = clock_ticks().map_err(|_| 17u64)?;
    sleep_ticks(2).map_err(|_| 18u64)?;
    let after = clock_ticks().map_err(|_| 19u64)?;
    if after <= before {
        return Err(20);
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
        exit(21);
    }
}

fn write_status(status: u64) {
    let mut buffer = [0; 20];
    let mut index = buffer.len();
    let mut value = status;
    loop {
        index -= 1;
        buffer[index] = b'0' + (value % 10) as u8;
        value /= 10;
        if value == 0 {
            break;
        }
    }
    write(&buffer[index..]);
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
