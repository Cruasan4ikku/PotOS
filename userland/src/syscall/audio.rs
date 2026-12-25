use super::{
    FileError, decode_result,
    transport::{invoke_descriptor_syscall, invoke_single_argument_syscall},
};
use os_abi::{AUDIO_MAX_WRITE_BYTES, syscall as abi_syscall};

pub struct Audio {
    descriptor: usize,
}

impl Audio {
    pub fn open() -> Result<Self, FileError> {
        let result = invoke_single_argument_syscall(abi_syscall::AUDIO_OPEN, 0);
        let descriptor = decode_result(result)?;
        if descriptor == 0 {
            return Err(FileError::Io);
        }
        Ok(Self { descriptor })
    }

    pub fn write_pcm(&mut self, pcm_s16le_stereo: &[u8]) -> Result<usize, FileError> {
        if pcm_s16le_stereo.is_empty()
            || pcm_s16le_stereo.len() > AUDIO_MAX_WRITE_BYTES
            || pcm_s16le_stereo.len() % 4 != 0
        {
            return Err(FileError::InvalidArgument);
        }
        decode_result(invoke_descriptor_syscall(
            abi_syscall::AUDIO_WRITE,
            self.descriptor as u64,
            pcm_s16le_stereo.as_ptr() as u64,
            pcm_s16le_stereo.len(),
        ))
    }

    pub fn close(self) -> Result<(), FileError> {
        match decode_result(invoke_single_argument_syscall(
            abi_syscall::AUDIO_CLOSE,
            self.descriptor as u64,
        ))? {
            0 => Ok(()),
            _ => Err(FileError::Io),
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn os_doom_audio_open() -> i64 {
    invoke_single_argument_syscall(abi_syscall::AUDIO_OPEN, 0)
}

#[unsafe(no_mangle)]
pub extern "C" fn os_doom_audio_write(handle: u64, buffer: *const u8, length: usize) -> i64 {
    invoke_descriptor_syscall(abi_syscall::AUDIO_WRITE, handle, buffer as u64, length)
}

#[unsafe(no_mangle)]
pub extern "C" fn os_doom_audio_close(handle: u64) -> i64 {
    invoke_single_argument_syscall(abi_syscall::AUDIO_CLOSE, handle)
}
