use core::ffi::c_int;

#[unsafe(no_mangle)]
#[inline(never)]
pub extern "C" fn tolower(value: c_int) -> c_int {
    if (b'A' as c_int..=b'Z' as c_int).contains(&value) {
        value + (b'a' as c_int - b'A' as c_int)
    } else {
        value
    }
}

#[unsafe(no_mangle)]
#[inline(never)]
pub extern "C" fn toupper(value: c_int) -> c_int {
    if (b'a' as c_int..=b'z' as c_int).contains(&value) {
        value - (b'a' as c_int - b'A' as c_int)
    } else {
        value
    }
}

#[unsafe(no_mangle)]
#[inline(never)]
pub extern "C" fn isalnum(value: c_int) -> c_int {
    c_int::from(isalpha(value) != 0 || isdigit(value) != 0)
}

#[unsafe(no_mangle)]
#[inline(never)]
pub extern "C" fn isalpha(value: c_int) -> c_int {
    c_int::from(islower(value) != 0 || isupper(value) != 0)
}

#[unsafe(no_mangle)]
#[inline(never)]
pub extern "C" fn iscntrl(value: c_int) -> c_int {
    c_int::from((0..=0x1f).contains(&value) || value == 0x7f)
}

#[unsafe(no_mangle)]
#[inline(never)]
pub extern "C" fn isdigit(value: c_int) -> c_int {
    c_int::from((b'0' as c_int..=b'9' as c_int).contains(&value))
}

#[unsafe(no_mangle)]
#[inline(never)]
pub extern "C" fn isgraph(value: c_int) -> c_int {
    c_int::from((0x21..=0x7e).contains(&value))
}

#[unsafe(no_mangle)]
#[inline(never)]
pub extern "C" fn islower(value: c_int) -> c_int {
    c_int::from((b'a' as c_int..=b'z' as c_int).contains(&value))
}

#[unsafe(no_mangle)]
#[inline(never)]
pub extern "C" fn isprint(value: c_int) -> c_int {
    c_int::from((0x20..=0x7e).contains(&value))
}

#[unsafe(no_mangle)]
#[inline(never)]
pub extern "C" fn ispunct(value: c_int) -> c_int {
    c_int::from(isgraph(value) != 0 && isalnum(value) == 0)
}

#[unsafe(no_mangle)]
#[inline(never)]
pub extern "C" fn isspace(value: c_int) -> c_int {
    c_int::from(matches!(value, 0x09..=0x0d | 0x20))
}

#[unsafe(no_mangle)]
#[inline(never)]
pub extern "C" fn isupper(value: c_int) -> c_int {
    c_int::from((b'A' as c_int..=b'Z' as c_int).contains(&value))
}

#[unsafe(no_mangle)]
#[inline(never)]
pub extern "C" fn isxdigit(value: c_int) -> c_int {
    c_int::from(
        isdigit(value) != 0
            || (b'a' as c_int..=b'f' as c_int).contains(&value)
            || (b'A' as c_int..=b'F' as c_int).contains(&value),
    )
}
