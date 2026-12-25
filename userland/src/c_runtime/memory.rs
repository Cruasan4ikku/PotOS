use alloc::alloc::{alloc, dealloc};
use core::alloc::Layout;
use core::ffi::{c_int, c_void};
use core::mem::{align_of, size_of};
use core::ptr;

const C_ALLOCATION_ALIGNMENT: usize = align_of::<u128>();

#[repr(C, align(16))]
struct AllocationHeader {
    payload_size: usize,
    layout_size: usize,
}

#[unsafe(no_mangle)]
#[inline(never)]
pub extern "C" fn malloc(size: usize) -> *mut c_void {
    let payload_size = size.max(1);
    let Some(layout_size) = size_of::<AllocationHeader>().checked_add(payload_size) else {
        return ptr::null_mut();
    };
    let Ok(layout) = Layout::from_size_align(layout_size, C_ALLOCATION_ALIGNMENT) else {
        return ptr::null_mut();
    };
    let allocation = unsafe { alloc(layout) };
    if allocation.is_null() {
        return ptr::null_mut();
    }

    unsafe {
        allocation
            .cast::<AllocationHeader>()
            .write(AllocationHeader {
                payload_size,
                layout_size,
            });
        allocation.add(size_of::<AllocationHeader>()).cast()
    }
}

/// # Safety
/// `pointer` must be null or returned by this module's allocation functions.
#[unsafe(no_mangle)]
#[inline(never)]
pub unsafe extern "C" fn free(pointer: *mut c_void) {
    if pointer.is_null() {
        return;
    }

    let header = unsafe {
        pointer
            .cast::<u8>()
            .sub(size_of::<AllocationHeader>())
            .cast::<AllocationHeader>()
    };
    let allocation = unsafe { header.read() };
    // The metadata was written by malloc for this exact allocation layout.
    let layout = unsafe {
        Layout::from_size_align_unchecked(allocation.layout_size, C_ALLOCATION_ALIGNMENT)
    };
    unsafe {
        dealloc(header.cast(), layout);
    }
}

#[unsafe(no_mangle)]
#[inline(never)]
pub extern "C" fn calloc(count: usize, size: usize) -> *mut c_void {
    let Some(total_size) = count.checked_mul(size) else {
        return ptr::null_mut();
    };
    let pointer = malloc(total_size);
    if !pointer.is_null() {
        unsafe {
            ptr::write_bytes(pointer.cast::<u8>(), 0, total_size);
        }
    }
    pointer
}

/// # Safety
/// `pointer` must be null or returned by this module's allocation functions.
#[unsafe(no_mangle)]
#[inline(never)]
pub unsafe extern "C" fn realloc(pointer: *mut c_void, new_size: usize) -> *mut c_void {
    if pointer.is_null() {
        return malloc(new_size);
    }
    if new_size == 0 {
        unsafe {
            free(pointer);
        }
        return ptr::null_mut();
    }

    let header = unsafe {
        pointer
            .cast::<u8>()
            .sub(size_of::<AllocationHeader>())
            .cast::<AllocationHeader>()
    };
    let old_size = unsafe { (*header).payload_size };
    let new_pointer = malloc(new_size);
    if new_pointer.is_null() {
        return ptr::null_mut();
    }

    unsafe {
        ptr::copy_nonoverlapping(
            pointer.cast::<u8>(),
            new_pointer.cast::<u8>(),
            old_size.min(new_size),
        );
        free(pointer);
    }
    new_pointer
}

/// # Safety
/// Both ranges must be valid for `count` bytes and must not overlap.
#[unsafe(no_mangle)]
#[inline(never)]
pub unsafe extern "C" fn memcpy(
    destination: *mut c_void,
    source: *const c_void,
    count: usize,
) -> *mut c_void {
    let destination_bytes = destination.cast::<u8>();
    let source_bytes = source.cast::<u8>();
    for index in 0..count {
        let byte = unsafe { source_bytes.add(index).read_volatile() };
        unsafe {
            destination_bytes.add(index).write_volatile(byte);
        }
    }
    destination
}

/// # Safety
/// Both ranges must be valid for `count` bytes.
#[unsafe(no_mangle)]
#[inline(never)]
pub unsafe extern "C" fn memmove(
    destination: *mut c_void,
    source: *const c_void,
    count: usize,
) -> *mut c_void {
    let destination_address = destination as usize;
    let source_address = source as usize;
    if destination_address > source_address && destination_address - source_address < count {
        for index in (0..count).rev() {
            let byte = unsafe { source.cast::<u8>().add(index).read_volatile() };
            unsafe {
                destination.cast::<u8>().add(index).write_volatile(byte);
            }
        }
    } else {
        for index in 0..count {
            let byte = unsafe { source.cast::<u8>().add(index).read_volatile() };
            unsafe {
                destination.cast::<u8>().add(index).write_volatile(byte);
            }
        }
    }
    destination
}

/// # Safety
/// `destination` must be valid for writes of `count` bytes.
#[unsafe(no_mangle)]
#[inline(never)]
pub unsafe extern "C" fn memset(
    destination: *mut c_void,
    value: c_int,
    count: usize,
) -> *mut c_void {
    let destination = destination.cast::<u8>();
    for index in 0..count {
        unsafe {
            destination.add(index).write_volatile(value as u8);
        }
    }
    destination.cast()
}

/// # Safety
/// Both ranges must be valid for reads of `count` bytes.
#[unsafe(no_mangle)]
#[inline(never)]
pub unsafe extern "C" fn memcmp(left: *const c_void, right: *const c_void, count: usize) -> c_int {
    for index in 0..count {
        let left_byte = unsafe { left.cast::<u8>().add(index).read_volatile() };
        let right_byte = unsafe { right.cast::<u8>().add(index).read_volatile() };
        if left_byte != right_byte {
            return c_int::from(left_byte > right_byte) - c_int::from(left_byte < right_byte);
        }
    }
    0
}

/// # Safety
/// `memory` must be readable for `count` bytes.
#[unsafe(no_mangle)]
#[inline(never)]
pub unsafe extern "C" fn memchr(memory: *const c_void, value: c_int, count: usize) -> *mut c_void {
    let memory = memory.cast::<u8>();
    for index in 0..count {
        if unsafe { memory.add(index).read_volatile() } == value as u8 {
            return unsafe { memory.add(index).cast_mut().cast() };
        }
    }
    ptr::null_mut()
}

const _: () = assert!(size_of::<AllocationHeader>() == C_ALLOCATION_ALIGNMENT);
