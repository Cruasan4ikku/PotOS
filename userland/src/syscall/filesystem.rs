use super::{
    FileError, decode_result,
    transport::{invoke_descriptor_syscall, invoke_file_syscall, invoke_single_argument_syscall},
};
use os_abi::syscall as abi_syscall;

pub fn read_file(path: &str, output: &mut [u8]) -> Result<usize, FileError> {
    let result = invoke_file_syscall(
        abi_syscall::FILE_READ,
        path,
        output.as_mut_ptr(),
        output.len(),
    );
    decode_result(result)
}

pub fn write_file(path: &str, contents: &[u8]) -> Result<(), FileError> {
    let result = invoke_file_syscall(
        abi_syscall::FILE_WRITE,
        path,
        contents.as_ptr().cast_mut(),
        contents.len(),
    );
    match decode_result(result)? {
        0 => Ok(()),
        _ => Err(FileError::Io),
    }
}

pub fn create_directory(path: &str) -> Result<(), FileError> {
    let result = invoke_descriptor_syscall(
        abi_syscall::FILE_CREATE_DIRECTORY,
        path.as_ptr() as u64,
        path.len() as u64,
        0,
    );
    match decode_result(result)? {
        0 => Ok(()),
        _ => Err(FileError::Io),
    }
}

pub struct File {
    descriptor: usize,
}

impl File {
    pub fn open(path: &str) -> Result<Self, FileError> {
        Self::open_with_syscall(abi_syscall::FILE_OPEN, path)
    }

    pub fn create(path: &str) -> Result<Self, FileError> {
        Self::open_with_syscall(abi_syscall::FILE_CREATE, path)
    }

    pub fn read(&mut self, output: &mut [u8]) -> Result<usize, FileError> {
        let result = invoke_descriptor_syscall(
            abi_syscall::FILE_READ_HANDLE,
            self.descriptor as u64,
            output.as_mut_ptr() as u64,
            output.len(),
        );
        decode_result(result)
    }

    pub fn seek(&mut self, offset: u64) -> Result<u64, FileError> {
        let result =
            invoke_descriptor_syscall(abi_syscall::FILE_SEEK, self.descriptor as u64, offset, 0);
        u64::try_from(decode_result(result)?).map_err(|_| FileError::TooLarge)
    }

    pub fn size(&self) -> Result<u64, FileError> {
        let result =
            invoke_descriptor_syscall(abi_syscall::FILE_SIZE, self.descriptor as u64, 0, 0);
        u64::try_from(decode_result(result)?).map_err(|_| FileError::TooLarge)
    }

    pub fn write(&mut self, contents: &[u8]) -> Result<usize, FileError> {
        let result = invoke_descriptor_syscall(
            abi_syscall::FILE_WRITE_HANDLE,
            self.descriptor as u64,
            contents.as_ptr() as u64,
            contents.len(),
        );
        decode_result(result)
    }

    pub fn close(self) -> Result<(), FileError> {
        let result =
            invoke_single_argument_syscall(abi_syscall::FILE_CLOSE, self.descriptor as u64);
        match decode_result(result)? {
            0 => Ok(()),
            _ => Err(FileError::Io),
        }
    }

    fn open_with_syscall(number: u64, path: &str) -> Result<Self, FileError> {
        let result = invoke_descriptor_syscall(number, path.as_ptr() as u64, path.len() as u64, 0);
        let descriptor = decode_result(result)?;
        if descriptor == 0 {
            return Err(FileError::Io);
        }
        Ok(Self { descriptor })
    }
}
