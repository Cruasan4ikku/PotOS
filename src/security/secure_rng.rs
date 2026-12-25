use core::arch::asm;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    Unsupported,
    RetriesExhausted,
}

pub fn fill_bytes(output: &mut [u8]) -> Result<(), Error> {
    if !rdrand_supported() {
        return Err(Error::Unsupported);
    }
    let mut offset = 0;
    while offset < output.len() {
        let value = random_u64()?;
        let bytes = value.to_ne_bytes();
        let count = (output.len() - offset).min(bytes.len());
        output[offset..offset + count].copy_from_slice(&bytes[..count]);
        offset += count;
    }
    Ok(())
}

fn rdrand_supported() -> bool {
    let mut ecx: u32;
    unsafe {
        asm!(
            "push rbx",
            "mov eax, 1",
            "xor ecx, ecx",
            "cpuid",
            "mov {0:e}, ecx",
            "pop rbx",
            out(reg) ecx,
            out("eax") _,
            out("edx") _,
            options(nostack, nomem),
        );
    }
    ecx & (1 << 30) != 0
}

fn random_u64() -> Result<u64, Error> {
    for _ in 0..10 {
        let mut value: u64;
        let success: u8;
        unsafe {
            asm!(
                "rdrand {value}",
                "setc {success}",
                value = out(reg) value,
                success = out(reg_byte) success,
                options(nostack, nomem),
            );
        }
        if success != 0 {
            return Ok(value);
        }
    }
    Err(Error::RetriesExhausted)
}
