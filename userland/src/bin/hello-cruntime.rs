#![no_std]
#![no_main]

use core::arch::asm;
use core::ffi::c_void;
use core::panic::PanicInfo;
use hello_user::c_runtime::{
    calloc, free, malloc, memchr, memcmp, memcpy, memmove, memset, realloc, strcat, strchr, strcmp,
    strcpy, strlen, strncat, strncmp, strncpy, strnlen, strrchr, strstr,
};
use hello_user::syscall::{File, FileError};
use os_abi::syscall as abi_syscall;

unsafe extern "C" {
    fn c_runtime_c_smoke() -> i32;
    fn c_runtime_math_smoke() -> i32;
    fn c_runtime_file_smoke() -> i32;
    fn c_runtime_stdio_smoke() -> i32;
}

static CALLOC_OVERFLOW_COUNT: usize = usize::MAX;
static MALLOC_FUNCTION: extern "C" fn(usize) -> *mut c_void = malloc;
static FREE_FUNCTION: unsafe extern "C" fn(*mut c_void) = free;
static CALLOC_FUNCTION: extern "C" fn(usize, usize) -> *mut c_void = calloc;
static REALLOC_FUNCTION: unsafe extern "C" fn(*mut c_void, usize) -> *mut c_void = realloc;
static MEMCPY_FUNCTION: unsafe extern "C" fn(*mut c_void, *const c_void, usize) -> *mut c_void =
    memcpy;
static MEMMOVE_FUNCTION: unsafe extern "C" fn(*mut c_void, *const c_void, usize) -> *mut c_void =
    memmove;
static MEMSET_FUNCTION: unsafe extern "C" fn(*mut c_void, i32, usize) -> *mut c_void = memset;
static MEMCMP_FUNCTION: unsafe extern "C" fn(*const c_void, *const c_void, usize) -> i32 = memcmp;
static MEMCHR_FUNCTION: unsafe extern "C" fn(*const c_void, i32, usize) -> *mut c_void = memchr;
static STRLEN_FUNCTION: unsafe extern "C" fn(*const i8) -> usize = strlen;
static STRNLEN_FUNCTION: unsafe extern "C" fn(*const i8, usize) -> usize = strnlen;
static STRCMP_FUNCTION: unsafe extern "C" fn(*const i8, *const i8) -> i32 = strcmp;
static STRNCMP_FUNCTION: unsafe extern "C" fn(*const i8, *const i8, usize) -> i32 = strncmp;
static STRCPY_FUNCTION: unsafe extern "C" fn(*mut i8, *const i8) -> *mut i8 = strcpy;
static STRNCPY_FUNCTION: unsafe extern "C" fn(*mut i8, *const i8, usize) -> *mut i8 = strncpy;
static STRCAT_FUNCTION: unsafe extern "C" fn(*mut i8, *const i8) -> *mut i8 = strcat;
static STRNCAT_FUNCTION: unsafe extern "C" fn(*mut i8, *const i8, usize) -> *mut i8 = strncat;
static STRCHR_FUNCTION: unsafe extern "C" fn(*const i8, i32) -> *mut i8 = strchr;
static STRRCHR_FUNCTION: unsafe extern "C" fn(*const i8, i32) -> *mut i8 = strrchr;
static STRSTR_FUNCTION: unsafe extern "C" fn(*const i8, *const i8) -> *mut i8 = strstr;

#[unsafe(no_mangle)]
pub extern "C" fn _start() -> ! {
    match run() {
        Ok(()) => {
            write(b"Ring 3: C allocation, file, and stdio tests passed\r\n");
            exit(0);
        }
        Err(status) => {
            let message = match status {
                1 => b"C runtime: malloc failed\r\n" as &[u8],
                2 => b"C runtime: malloc alignment failed\r\n",
                3 => b"C runtime: realloc failed\r\n",
                4 => b"C runtime: realloc did not preserve data\r\n",
                5 => b"C runtime: calloc failed\r\n",
                6 => b"C runtime: calloc did not zero memory\r\n",
                7 => b"C runtime: calloc overflow was accepted\r\n",
                8 => b"C runtime: realloc(0) did not free\r\n",
                10 => b"C runtime: overflow test value was invalid\r\n",
                11 => b"C runtime: memory primitive test failed\r\n",
                12 => b"C runtime: string length or comparison failed\r\n",
                13 => b"C runtime: string copy or concatenation failed\r\n",
                14 => b"C runtime: string search failed\r\n",
                15 => b"C runtime: compiled C caller failed\r\n",
                19 => b"C runtime: C stack alignment failed\r\n",
                106 => b"C runtime: math function test failed\r\n",
                107 => b"C runtime: atof parsing test failed\r\n",
                108 => b"C runtime: atof exponent parsing failed\r\n",
                109 => b"C runtime: atof negative exponent parsing failed\r\n",
                110 => b"C runtime: atof invalid input handling failed\r\n",
                16 => b"C runtime: file fixture creation failed\r\n",
                17 => b"C runtime: file fixture write failed\r\n",
                18 => b"C runtime: file fixture close failed\r\n",
                20 => b"C runtime: C file ABI open failed\r\n",
                21 => b"C runtime: C file ABI size query failed\r\n",
                22 => b"C runtime: C file ABI read failed\r\n",
                23 => b"C runtime: C file ABI seek failed\r\n",
                24 => b"C runtime: C file ABI invalid seek was accepted\r\n",
                25 => b"C runtime: C file ABI close failed\r\n",
                26 => b"C runtime: C file ABI stale handle was accepted\r\n",
                27 => b"C runtime: WAD file adapter open failed\r\n",
                28 => b"C runtime: WAD file adapter length failed\r\n",
                29 => b"C runtime: WAD file adapter read failed\r\n",
                30 => b"C runtime: WAD file adapter returned wrong data\r\n",
                31 => b"C runtime: WAD file adapter accepted invalid offset\r\n",
                32 => b"C runtime: WAD file adapter close failed\r\n",
                33 => b"C runtime: WAD adapter large read allocation failed\r\n",
                34 => b"C runtime: WAD adapter large file open failed\r\n",
                35 => b"C runtime: WAD adapter large read failed\r\n",
                36 => b"C runtime: WAD adapter large read returned wrong data\r\n",
                37 => b"C runtime: WAD adapter large read close failed\r\n",
                40 => b"C runtime: WAD fixture creation failed\r\n",
                41 => b"C runtime: WAD fixture write failed\r\n",
                42 => b"C runtime: WAD fixture close failed\r\n",
                43 => b"C runtime: large file fixture creation failed\r\n",
                44 => b"C runtime: large file first write failed\r\n",
                46 => b"C runtime: large file second write failed\r\n",
                48 => b"C runtime: large file fixture close failed\r\n",
                59 => b"C runtime: C file write allocation failed\r\n",
                60 => b"C runtime: C file create failed\r\n",
                61 => b"C runtime: C file write failed\r\n",
                62 => b"C runtime: C file write close failed\r\n",
                63 => b"C runtime: C file reopen failed\r\n",
                64 => b"C runtime: C file write size check failed\r\n",
                65 => b"C runtime: C file readback failed\r\n",
                66 => b"C runtime: C file write contents mismatch\r\n",
                67 => b"C runtime: C file readback close failed\r\n",
                68 => b"C runtime: stale C write handle was accepted\r\n",
                81 => b"C stdio: output stream open failed\r\n",
                82 => b"C stdio: write count or stream position failed\r\n",
                83 => b"C stdio: flush failed\r\n",
                84 => b"C stdio: output stream close failed\r\n",
                85 => b"C stdio: input stream open failed\r\n",
                86 => b"C stdio: seek to end failed\r\n",
                87 => b"C stdio: seek from end failed\r\n",
                88 => b"C stdio: tail read failed\r\n",
                89 => b"C stdio: tail data mismatch\r\n",
                90 => b"C stdio: end-of-file indicator failed\r\n",
                91 => b"C stdio: clearerr failed\r\n",
                92 => b"C stdio: invalid seek was accepted\r\n",
                93 => b"C stdio: rewind failed\r\n",
                94 => b"C stdio: prefix read failed\r\n",
                95 => b"C stdio: input stream close failed\r\n",
                96 => b"C stdio: write-only stream open failed\r\n",
                97 => b"C stdio: write-only stream accepted reads\r\n",
                98 => b"C stdio: write-only stream close failed\r\n",
                99 => b"C stdio: write size overflow was accepted\r\n",
                100 => b"C stdio: read size overflow was accepted\r\n",
                101 => b"C stdio: integer scanning failed\r\n",
                102 => b"C stdio: snprintf formatting failed\r\n",
                103 => b"C stdio: printf output failed\r\n",
                104 => b"C stdio: fprintf output failed\r\n",
                105 => b"C stdio: string output helpers failed\r\n",
                _ => b"C runtime: zero-size allocation failed\r\n",
            };
            write(message);
            exit(status);
        }
    }
}

fn run() -> Result<(), u64> {
    let pointer = c_malloc(32).cast::<u8>();
    if pointer.is_null() {
        return Err(1);
    }
    if pointer as usize % 16 != 0 {
        return Err(2);
    }
    unsafe {
        for index in 0..32 {
            pointer.add(index).write(index as u8);
        }
    }

    if !unsafe { c_realloc(pointer.cast(), usize::MAX) }.is_null() {
        unsafe {
            c_free(pointer.cast::<c_void>());
        }
        return Err(3);
    }

    let grown = unsafe { c_realloc(pointer.cast(), 64) }.cast::<u8>();
    if grown.is_null() {
        unsafe {
            c_free(pointer.cast::<c_void>());
        }
        return Err(3);
    }
    unsafe {
        for index in 0..32 {
            if grown.add(index).read() != index as u8 {
                c_free(grown.cast::<c_void>());
                return Err(4);
            }
        }
    }

    let shrunk = unsafe { c_realloc(grown.cast(), 8) }.cast::<u8>();
    if shrunk.is_null() {
        return Err(3);
    }
    unsafe {
        for index in 0..8 {
            if shrunk.add(index).read() != index as u8 {
                c_free(shrunk.cast::<c_void>());
                return Err(4);
            }
        }
        c_free(shrunk.cast::<c_void>());
    }

    let zeroed = c_calloc(8, 4).cast::<u8>();
    if zeroed.is_null() {
        return Err(5);
    }
    unsafe {
        for index in 0..32 {
            if zeroed.add(index).read() != 0 {
                c_free(zeroed.cast::<c_void>());
                return Err(6);
            }
        }
        c_free(zeroed.cast::<c_void>());
    }

    let overflow_count = unsafe { core::ptr::addr_of!(CALLOC_OVERFLOW_COUNT).read_volatile() };
    if overflow_count.checked_mul(2).is_some() {
        return Err(10);
    }
    let calloc_function = unsafe { core::ptr::addr_of!(CALLOC_FUNCTION).read_volatile() };
    if !calloc_function(overflow_count, 2).is_null() {
        return Err(7);
    }

    let zero_realloc = c_malloc(4);
    if zero_realloc.is_null() || !unsafe { c_realloc(zero_realloc, 0) }.is_null() {
        return Err(8);
    }
    unsafe {
        c_free(core::ptr::null_mut());
    }

    let zero_size = c_malloc(0);
    if zero_size.is_null() {
        return Err(9);
    }
    unsafe {
        c_free(zero_size);
    }

    test_memory_functions()?;
    test_string_functions()?;
    if unsafe { c_runtime_c_smoke() } != 0 {
        return Err(15);
    }
    let math_status = unsafe { c_runtime_math_smoke() };
    if math_status == 1 {
        return Err(106);
    }
    if (2..=5).contains(&math_status) {
        return Err(106 + math_status as u64 - 1);
    }
    if math_status != 0 {
        return Err(107);
    }
    let mut file = File::create("CRTFILE.BIN").map_err(|_| 16u64)?;
    if file.write(b"C file bridge").map_err(|_| 17u64)? != b"C file bridge".len() {
        return Err(17);
    }
    file.close().map_err(|_| 18u64)?;
    let mut wad = File::create("CRT.WAD").map_err(|_| 40u64)?;
    const WAD_BYTES: [u8; 32] = [
        b'I', b'W', b'A', b'D', 1, 0, 0, 0, 16, 0, 0, 0, b'D', b'E', b'M', b'O', 12, 0, 0, 0, 4, 0,
        0, 0, b'T', b'E', b'S', b'T', 0, 0, 0, 0,
    ];
    if wad.write(&WAD_BYTES).map_err(|_| 41u64)? != WAD_BYTES.len() {
        return Err(41);
    }
    wad.close().map_err(|_| 42u64)?;
    let mut large_file = File::create("CRTBIG.BIN").map_err(|_| 43u64)?;
    let prefix = [0x5A_u8; 4096];
    write_all(&mut large_file, &prefix).map_err(|_| 44u64)?;
    write_all(&mut large_file, &[0xA5; 4]).map_err(|_| 46u64)?;
    large_file.close().map_err(|_| 48u64)?;
    let c_file_status = unsafe { c_runtime_file_smoke() };
    if c_file_status != 0 {
        return Err(19 + c_file_status as u64);
    }
    let stdio_status = unsafe { c_runtime_stdio_smoke() };
    if stdio_status != 0 {
        return Err(80 + stdio_status as u64);
    }
    Ok(())
}

fn write_all(file: &mut File, mut contents: &[u8]) -> Result<(), FileError> {
    while !contents.is_empty() {
        let written = file.write(contents)?;
        if written == 0 {
            return Err(FileError::Io);
        }
        contents = &contents[written..];
    }
    Ok(())
}

fn test_memory_functions() -> Result<(), u64> {
    let source = [0x00_u8, 0x7F, 0x80, 0xFF];
    let mut copied = [0_u8; 4];
    let copy_result = unsafe {
        c_memcpy(
            copied.as_mut_ptr().cast(),
            source.as_ptr().cast(),
            source.len(),
        )
    };
    if copy_result != copied.as_mut_ptr().cast() || copied != source {
        return Err(11);
    }

    let set_result = unsafe { c_memset(copied.as_mut_ptr().cast(), 0x1FF, copied.len()) };
    if set_result != copied.as_mut_ptr().cast()
        || copied != [0xFF; 4]
        || unsafe { c_memcmp(source.as_ptr().cast(), copied.as_ptr().cast(), 4) } >= 0
        || unsafe { c_memcmp(source.as_ptr().cast(), source.as_ptr().cast(), 4) } != 0
    {
        return Err(11);
    }
    let found = unsafe { c_memchr(copied.as_ptr().cast(), 0xFF, copied.len()) };
    let missing = unsafe { c_memchr(copied.as_ptr().cast(), 0x7F, copied.len()) };
    if found != copied.as_mut_ptr().cast() || !missing.is_null() {
        return Err(11);
    }

    let mut overlap = *b"abcde";
    unsafe {
        c_memmove(
            overlap.as_mut_ptr().add(1).cast(),
            overlap.as_ptr().cast(),
            4,
        );
    }
    if overlap != *b"aabcd" {
        return Err(11);
    }
    unsafe {
        c_memmove(
            overlap.as_mut_ptr().cast(),
            overlap.as_ptr().add(1).cast(),
            4,
        );
    }
    if overlap != *b"abcdd" {
        return Err(11);
    }
    Ok(())
}

fn test_string_functions() -> Result<(), u64> {
    let text = c"doom!engine";
    if unsafe { c_strlen(text.as_ptr()) } != 11
        || unsafe { c_strnlen(text.as_ptr(), 5) } != 5
        || unsafe { c_strnlen(text.as_ptr(), 16) } != 11
        || unsafe { c_strcmp(text.as_ptr(), c"doom!engine".as_ptr()) } != 0
        || unsafe { c_strcmp(c"abc".as_ptr(), c"abd".as_ptr()) } >= 0
        || unsafe { c_strncmp(c"doom!one".as_ptr(), c"doom!two".as_ptr(), 5) } != 0
        || unsafe { c_strncmp(c"abz".as_ptr(), c"aba".as_ptr(), 3) } <= 0
    {
        return Err(12);
    }

    let mut copied = [0x7F_i8; 16];
    let copy_result = unsafe { c_strcpy(copied.as_mut_ptr(), c"doom".as_ptr()) };
    if copy_result != copied.as_mut_ptr() {
        return Err(13);
    }
    unsafe {
        c_strcat(copied.as_mut_ptr(), c"!".as_ptr());
        c_strncat(copied.as_mut_ptr(), c"engine".as_ptr(), 3);
    }
    if unsafe { c_strcmp(copied.as_ptr(), c"doom!eng".as_ptr()) } != 0 {
        return Err(13);
    }

    let mut padded = [0x7F_i8; 6];
    unsafe {
        c_strncpy(padded.as_mut_ptr(), c"os".as_ptr(), padded.len());
    }
    if padded != [b'o' as i8, b's' as i8, 0, 0, 0, 0] {
        return Err(13);
    }
    let mut truncated = [0_i8; 2];
    unsafe {
        c_strncpy(truncated.as_mut_ptr(), c"osx".as_ptr(), truncated.len());
    }
    if truncated != [b'o' as i8, b's' as i8] {
        return Err(13);
    }

    let first_o = unsafe { c_strchr(text.as_ptr(), b'o' as i32) };
    let nul = unsafe { c_strchr(text.as_ptr(), 0) };
    let last_o = unsafe { c_strrchr(c"doom room".as_ptr(), b'o' as i32) };
    let substring = unsafe { c_strstr(text.as_ptr(), c"engine".as_ptr()) };
    let empty_needle = unsafe { c_strstr(text.as_ptr(), c"".as_ptr()) };
    let missing = unsafe { c_strstr(text.as_ptr(), c"quake".as_ptr()) };
    if first_o != unsafe { text.as_ptr().add(1).cast_mut() }
        || nul != unsafe { text.as_ptr().add(11).cast_mut() }
        || last_o != unsafe { c"doom room".as_ptr().add(7).cast_mut() }
        || substring != unsafe { text.as_ptr().add(5).cast_mut() }
        || empty_needle != text.as_ptr().cast_mut()
        || !missing.is_null()
    {
        return Err(14);
    }
    Ok(())
}

fn c_malloc(size: usize) -> *mut c_void {
    let function = unsafe { core::ptr::addr_of!(MALLOC_FUNCTION).read_volatile() };
    function(size)
}

unsafe fn c_free(pointer: *mut c_void) {
    let function = unsafe { core::ptr::addr_of!(FREE_FUNCTION).read_volatile() };
    unsafe {
        function(pointer);
    }
}

fn c_calloc(count: usize, size: usize) -> *mut c_void {
    let function = unsafe { core::ptr::addr_of!(CALLOC_FUNCTION).read_volatile() };
    function(count, size)
}

unsafe fn c_realloc(pointer: *mut c_void, size: usize) -> *mut c_void {
    let function = unsafe { core::ptr::addr_of!(REALLOC_FUNCTION).read_volatile() };
    unsafe { function(pointer, size) }
}

unsafe fn c_memcpy(destination: *mut c_void, source: *const c_void, count: usize) -> *mut c_void {
    let function = unsafe { core::ptr::addr_of!(MEMCPY_FUNCTION).read_volatile() };
    unsafe { function(destination, source, count) }
}

unsafe fn c_memmove(destination: *mut c_void, source: *const c_void, count: usize) {
    let function = unsafe { core::ptr::addr_of!(MEMMOVE_FUNCTION).read_volatile() };
    unsafe {
        function(destination, source, count);
    }
}

unsafe fn c_memset(destination: *mut c_void, value: i32, count: usize) -> *mut c_void {
    let function = unsafe { core::ptr::addr_of!(MEMSET_FUNCTION).read_volatile() };
    unsafe { function(destination, value, count) }
}

unsafe fn c_memcmp(left: *const c_void, right: *const c_void, count: usize) -> i32 {
    let function = unsafe { core::ptr::addr_of!(MEMCMP_FUNCTION).read_volatile() };
    unsafe { function(left, right, count) }
}

unsafe fn c_memchr(memory: *const c_void, value: i32, count: usize) -> *mut c_void {
    let function = unsafe { core::ptr::addr_of!(MEMCHR_FUNCTION).read_volatile() };
    unsafe { function(memory, value, count) }
}

unsafe fn c_strlen(string: *const i8) -> usize {
    let function = unsafe { core::ptr::addr_of!(STRLEN_FUNCTION).read_volatile() };
    unsafe { function(string) }
}

unsafe fn c_strnlen(string: *const i8, maximum: usize) -> usize {
    let function = unsafe { core::ptr::addr_of!(STRNLEN_FUNCTION).read_volatile() };
    unsafe { function(string, maximum) }
}

unsafe fn c_strcmp(left: *const i8, right: *const i8) -> i32 {
    let function = unsafe { core::ptr::addr_of!(STRCMP_FUNCTION).read_volatile() };
    unsafe { function(left, right) }
}

unsafe fn c_strncmp(left: *const i8, right: *const i8, maximum: usize) -> i32 {
    let function = unsafe { core::ptr::addr_of!(STRNCMP_FUNCTION).read_volatile() };
    unsafe { function(left, right, maximum) }
}

unsafe fn c_strcpy(destination: *mut i8, source: *const i8) -> *mut i8 {
    let function = unsafe { core::ptr::addr_of!(STRCPY_FUNCTION).read_volatile() };
    unsafe { function(destination, source) }
}

unsafe fn c_strncpy(destination: *mut i8, source: *const i8, count: usize) {
    let function = unsafe { core::ptr::addr_of!(STRNCPY_FUNCTION).read_volatile() };
    unsafe {
        function(destination, source, count);
    }
}

unsafe fn c_strcat(destination: *mut i8, source: *const i8) {
    let function = unsafe { core::ptr::addr_of!(STRCAT_FUNCTION).read_volatile() };
    unsafe {
        function(destination, source);
    }
}

unsafe fn c_strncat(destination: *mut i8, source: *const i8, count: usize) {
    let function = unsafe { core::ptr::addr_of!(STRNCAT_FUNCTION).read_volatile() };
    unsafe {
        function(destination, source, count);
    }
}

unsafe fn c_strchr(string: *const i8, value: i32) -> *mut i8 {
    let function = unsafe { core::ptr::addr_of!(STRCHR_FUNCTION).read_volatile() };
    unsafe { function(string, value) }
}

unsafe fn c_strrchr(string: *const i8, value: i32) -> *mut i8 {
    let function = unsafe { core::ptr::addr_of!(STRRCHR_FUNCTION).read_volatile() };
    unsafe { function(string, value) }
}

unsafe fn c_strstr(haystack: *const i8, needle: *const i8) -> *mut i8 {
    let function = unsafe { core::ptr::addr_of!(STRSTR_FUNCTION).read_volatile() };
    unsafe { function(haystack, needle) }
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
        exit(10);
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
