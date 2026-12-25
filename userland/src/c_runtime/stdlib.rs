use core::arch::asm;
use core::ffi::{c_char, c_int};
use os_abi::syscall as abi_syscall;

#[unsafe(no_mangle)]
#[inline(never)]
pub unsafe extern "C" fn atoi(string: *const c_char) -> c_int {
    let bytes = string.cast::<u8>();
    let mut index = 0;
    let mut byte = unsafe { bytes.add(index).read_volatile() };
    while matches!(byte, b' ' | b'\t' | b'\n' | b'\r' | 0x0B | 0x0C) {
        index += 1;
        byte = unsafe { bytes.add(index).read_volatile() };
    }

    let negative = byte == b'-';
    if negative || byte == b'+' {
        index += 1;
    }

    let limit = if negative {
        c_int::MIN.unsigned_abs()
    } else {
        c_int::MAX as u32
    };
    let mut value = 0_u32;
    let mut found_digit = false;
    loop {
        byte = unsafe { bytes.add(index).read_volatile() };
        if !byte.is_ascii_digit() {
            break;
        }
        found_digit = true;
        value = value
            .saturating_mul(10)
            .saturating_add(u32::from(byte - b'0'))
            .min(limit);
        index += 1;
    }

    if !found_digit {
        return 0;
    }
    if negative {
        (-(i64::from(value))) as c_int
    } else {
        value as c_int
    }
}

#[unsafe(no_mangle)]
#[inline(never)]
pub extern "C" fn abs(value: c_int) -> c_int {
    value.wrapping_abs()
}

#[unsafe(no_mangle)]
pub extern "C" fn exit(status: c_int) -> ! {
    unsafe {
        asm!(
            "int 0x80",
            in("rax") abi_syscall::EXIT,
            in("rdi") status as i64 as u64,
            options(noreturn, nostack)
        );
    }
}
