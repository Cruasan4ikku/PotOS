use super::memory::{malloc, memcpy};
use core::ffi::{c_char, c_int};
use core::ptr;

/// # Safety
/// `string` must point to a readable NUL-terminated byte string.
#[unsafe(no_mangle)]
#[inline(never)]
pub unsafe extern "C" fn strlen(string: *const c_char) -> usize {
    let mut length = 0;
    while unsafe { string.cast::<u8>().add(length).read_volatile() } != 0 {
        length += 1;
    }
    length
}

/// # Safety
/// `string` must point to memory readable for at most `maximum` bytes.
#[unsafe(no_mangle)]
#[inline(never)]
pub unsafe extern "C" fn strnlen(string: *const c_char, maximum: usize) -> usize {
    let string = string.cast::<u8>();
    let mut length = 0;
    while length < maximum && unsafe { string.add(length).read_volatile() } != 0 {
        length += 1;
    }
    length
}

/// # Safety
/// Both pointers must point to readable NUL-terminated byte strings.
#[unsafe(no_mangle)]
#[inline(never)]
pub unsafe extern "C" fn strcmp(left: *const c_char, right: *const c_char) -> c_int {
    let mut index = 0;
    loop {
        let left_byte = unsafe { left.cast::<u8>().add(index).read_volatile() };
        let right_byte = unsafe { right.cast::<u8>().add(index).read_volatile() };
        if left_byte != right_byte {
            return c_int::from(left_byte > right_byte) - c_int::from(left_byte < right_byte);
        }
        if left_byte == 0 {
            return 0;
        }
        index += 1;
    }
}

/// # Safety
/// Both pointers must be readable for at most `maximum` bytes or until NUL.
#[unsafe(no_mangle)]
#[inline(never)]
pub unsafe extern "C" fn strncmp(
    left: *const c_char,
    right: *const c_char,
    maximum: usize,
) -> c_int {
    for index in 0..maximum {
        let left_byte = unsafe { left.cast::<u8>().add(index).read_volatile() };
        let right_byte = unsafe { right.cast::<u8>().add(index).read_volatile() };
        if left_byte != right_byte {
            return c_int::from(left_byte > right_byte) - c_int::from(left_byte < right_byte);
        }
        if left_byte == 0 {
            return 0;
        }
    }
    0
}

/// # Safety
/// Both pointers must point to readable NUL-terminated byte strings.
#[unsafe(no_mangle)]
#[inline(never)]
pub unsafe extern "C" fn strcasecmp(left: *const c_char, right: *const c_char) -> c_int {
    let mut index = 0;
    loop {
        let left_byte = unsafe { left.cast::<u8>().add(index).read_volatile() };
        let right_byte = unsafe { right.cast::<u8>().add(index).read_volatile() };
        let difference = ascii_tolower(left_byte) - ascii_tolower(right_byte);
        if difference != 0 || left_byte == 0 || right_byte == 0 {
            return difference;
        }
        index += 1;
    }
}

/// # Safety
/// Both pointers must be readable for at most `maximum` bytes or until NUL.
#[unsafe(no_mangle)]
#[inline(never)]
pub unsafe extern "C" fn strncasecmp(
    left: *const c_char,
    right: *const c_char,
    maximum: usize,
) -> c_int {
    for index in 0..maximum {
        let left_byte = unsafe { left.cast::<u8>().add(index).read_volatile() };
        let right_byte = unsafe { right.cast::<u8>().add(index).read_volatile() };
        let difference = ascii_tolower(left_byte) - ascii_tolower(right_byte);
        if difference != 0 || left_byte == 0 || right_byte == 0 {
            return difference;
        }
    }
    0
}

/// # Safety
/// `source` must be NUL-terminated and `destination` must have enough space.
#[unsafe(no_mangle)]
#[inline(never)]
pub unsafe extern "C" fn strcpy(destination: *mut c_char, source: *const c_char) -> *mut c_char {
    let mut index = 0;
    loop {
        let byte = unsafe { source.cast::<u8>().add(index).read_volatile() };
        unsafe {
            destination.cast::<u8>().add(index).write_volatile(byte);
        }
        if byte == 0 {
            return destination;
        }
        index += 1;
    }
}

/// # Safety
/// `string` must be a readable NUL-terminated byte string.
#[unsafe(no_mangle)]
#[inline(never)]
pub unsafe extern "C" fn strdup(string: *const c_char) -> *mut c_char {
    let Some(allocation_size) = (unsafe { strlen(string) }).checked_add(1) else {
        return ptr::null_mut();
    };
    let copy = malloc(allocation_size).cast::<c_char>();
    if copy.is_null() {
        return ptr::null_mut();
    }
    unsafe {
        memcpy(copy.cast(), string.cast(), allocation_size);
    }
    copy
}

/// # Safety
/// `source` must be readable until NUL or `count` bytes; `destination` must
/// have room for `count` bytes.
#[unsafe(no_mangle)]
#[inline(never)]
pub unsafe extern "C" fn strncpy(
    destination: *mut c_char,
    source: *const c_char,
    count: usize,
) -> *mut c_char {
    let mut index = 0;
    while index < count {
        let byte = unsafe { source.cast::<u8>().add(index).read_volatile() };
        unsafe {
            destination.cast::<u8>().add(index).write_volatile(byte);
        }
        index += 1;
        if byte == 0 {
            while index < count {
                unsafe {
                    destination.cast::<u8>().add(index).write_volatile(0);
                }
                index += 1;
            }
            break;
        }
    }
    destination
}

/// # Safety
/// Both pointers must be valid NUL-terminated strings and `destination` must
/// have enough space for the concatenated result.
#[unsafe(no_mangle)]
#[inline(never)]
pub unsafe extern "C" fn strcat(destination: *mut c_char, source: *const c_char) -> *mut c_char {
    let destination_length = unsafe { strlen(destination) };
    unsafe {
        strcpy(destination.add(destination_length), source);
    }
    destination
}

/// # Safety
/// Both pointers must be valid NUL-terminated strings and `destination` must
/// have enough space for the appended bytes and terminator.
#[unsafe(no_mangle)]
#[inline(never)]
pub unsafe extern "C" fn strncat(
    destination: *mut c_char,
    source: *const c_char,
    count: usize,
) -> *mut c_char {
    let destination_length = unsafe { strlen(destination) };
    let mut index = 0;
    while index < count {
        let byte = unsafe { source.cast::<u8>().add(index).read_volatile() };
        if byte == 0 {
            break;
        }
        unsafe {
            destination
                .cast::<u8>()
                .add(destination_length + index)
                .write_volatile(byte);
        }
        index += 1;
    }
    unsafe {
        destination
            .cast::<u8>()
            .add(destination_length + index)
            .write_volatile(0);
    }
    destination
}

/// # Safety
/// `string` must be a readable NUL-terminated byte string.
#[unsafe(no_mangle)]
#[inline(never)]
pub unsafe extern "C" fn strchr(string: *const c_char, value: c_int) -> *mut c_char {
    let string_bytes = string.cast::<u8>();
    let value = value as u8;
    let mut index = 0;
    loop {
        let byte = unsafe { string_bytes.add(index).read_volatile() };
        if byte == value {
            return unsafe { string_bytes.add(index).cast_mut().cast() };
        }
        if byte == 0 {
            return ptr::null_mut();
        }
        index += 1;
    }
}

/// # Safety
/// `string` must be a readable NUL-terminated byte string.
#[unsafe(no_mangle)]
#[inline(never)]
pub unsafe extern "C" fn strrchr(string: *const c_char, value: c_int) -> *mut c_char {
    let string_bytes = string.cast::<u8>();
    let value = value as u8;
    let mut index = 0;
    let mut found = ptr::null_mut();
    loop {
        let byte = unsafe { string_bytes.add(index).read_volatile() };
        if byte == value {
            found = unsafe { string_bytes.add(index).cast_mut().cast() };
        }
        if byte == 0 {
            return found;
        }
        index += 1;
    }
}

/// # Safety
/// Both pointers must point to readable NUL-terminated byte strings.
#[unsafe(no_mangle)]
#[inline(never)]
pub unsafe extern "C" fn strstr(haystack: *const c_char, needle: *const c_char) -> *mut c_char {
    let needle_length = unsafe { strlen(needle) };
    if needle_length == 0 {
        return haystack.cast_mut();
    }
    let mut start = 0;
    loop {
        let first = unsafe { haystack.cast::<u8>().add(start).read_volatile() };
        if first == 0 {
            return ptr::null_mut();
        }
        if first == unsafe { needle.cast::<u8>().read_volatile() } {
            let mut offset = 1;
            while offset < needle_length
                && unsafe {
                    haystack.cast::<u8>().add(start + offset).read_volatile()
                        == needle.cast::<u8>().add(offset).read_volatile()
                }
            {
                offset += 1;
            }
            if offset == needle_length {
                return unsafe { haystack.add(start).cast_mut() };
            }
        }
        start += 1;
    }
}

fn ascii_tolower(value: u8) -> c_int {
    if value.is_ascii_uppercase() {
        c_int::from(value + (b'a' - b'A'))
    } else {
        c_int::from(value)
    }
}
