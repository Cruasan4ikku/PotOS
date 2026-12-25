#![no_std]

static MESSAGE: &[u8] = b"hello from shared Rust code";

#[unsafe(no_mangle)]
pub static DYNAMIC_MAGIC: u64 = 0xD1A6_0000_5A17_0001;

#[unsafe(no_mangle)]
pub extern "C" fn dynamic_checksum(data: *const u8, length: usize) -> u64 {
    if data.is_null() || length == 0 || length > 4_096 {
        return 0;
    }

    let message = unsafe { core::ptr::addr_of!(MESSAGE).read_volatile() };
    if message.is_empty() {
        return 0;
    }
    let seed = unsafe { message.as_ptr().read_volatile() };
    let bytes = unsafe { core::slice::from_raw_parts(data, length) };
    bytes.iter().fold(u64::from(seed), |checksum, byte| {
        checksum.rotate_left(5) ^ u64::from(*byte)
    })
}
