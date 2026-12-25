use super::{
    FileError, decode_result,
    transport::{invoke_descriptor_syscall, invoke_single_argument_syscall},
};
use os_abi::{InputEvent, syscall as abi_syscall};

pub struct Input {
    descriptor: usize,
}

impl Input {
    pub fn open() -> Result<Self, FileError> {
        let result = invoke_single_argument_syscall(abi_syscall::INPUT_OPEN, 0);
        let descriptor = decode_result(result)?;
        if descriptor == 0 {
            return Err(FileError::Io);
        }
        Ok(Self { descriptor })
    }

    pub fn try_read_event(&mut self) -> Result<Option<InputEvent>, FileError> {
        let mut event = InputEvent::EMPTY;
        let result = invoke_descriptor_syscall(
            abi_syscall::INPUT_READ_EVENT,
            self.descriptor as u64,
            &mut event as *mut InputEvent as u64,
            core::mem::size_of::<InputEvent>(),
        );
        match decode_result(result)? {
            0 => Ok(None),
            1 => Ok(Some(event)),
            _ => Err(FileError::Io),
        }
    }

    pub fn close(self) -> Result<(), FileError> {
        let result =
            invoke_single_argument_syscall(abi_syscall::INPUT_CLOSE, self.descriptor as u64);
        match decode_result(result)? {
            0 => Ok(()),
            _ => Err(FileError::Io),
        }
    }
}
