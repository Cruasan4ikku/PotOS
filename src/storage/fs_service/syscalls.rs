use super::*;

pub(crate) fn close_process(process_id: u64) {
    let mut state = FILE_SERVICE.lock();
    for handle in &mut state.handles {
        if handle.process_id == process_id {
            *handle = OpenFileHandle::EMPTY;
        }
    }
}

pub(crate) fn syscall_open_read(user_name: u64, name_length: u64) -> u64 {
    let (name, name_length) = match copy_user_name(user_name, name_length) {
        Ok(name) => name,
        Err(code) => return errno(code),
    };
    let Ok(name) = core::str::from_utf8(&name[..name_length]) else {
        return errno(abi_error::INVALID_ARGUMENT);
    };
    let Some(process_id) = crate::scheduler::current_user_process_id() else {
        return errno(abi_error::BAD_DESCRIPTOR);
    };

    let mut state = FILE_SERVICE.lock();
    let slot = match reserve_handle_slot(&state, process_id) {
        Ok(slot) => slot,
        Err(error) => return service_error_errno(error),
    };
    let file = {
        let (device, filesystem) = state.device_and_filesystem();
        let Some(device) = device.as_mut() else {
            return service_error_errno(Error::NoDevice);
        };
        let Some(filesystem) = filesystem.as_ref() else {
            return service_error_errno(Error::NotMounted);
        };
        match filesystem.open_file(device, name) {
            Ok(file) => file,
            Err(error) => return service_error_errno(Error::Filesystem(error)),
        }
    };
    if state.handles.iter().any(|handle| {
        handle.process_id != 0
            && same_file_entry(&handle.file, &file)
            && handle.mode == HandleMode::Write
    }) {
        return service_error_errno(Error::Busy);
    }
    state.handles[slot] = OpenFileHandle {
        process_id,
        mode: HandleMode::Read,
        offset: 0,
        file,
    };
    (slot + 1) as u64
}

pub(crate) fn syscall_create_file(user_name: u64, name_length: u64) -> u64 {
    let (name, name_length) = match copy_user_name(user_name, name_length) {
        Ok(name) => name,
        Err(code) => return errno(code),
    };
    let Ok(name) = core::str::from_utf8(&name[..name_length]) else {
        return errno(abi_error::INVALID_ARGUMENT);
    };
    let Some(process_id) = crate::scheduler::current_user_process_id() else {
        return errno(abi_error::BAD_DESCRIPTOR);
    };

    let mut state = FILE_SERVICE.lock();
    let slot = match reserve_handle_slot(&state, process_id) {
        Ok(slot) => slot,
        Err(error) => return service_error_errno(error),
    };
    let existing_file = {
        let (device, filesystem) = state.device_and_filesystem();
        let Some(device) = device.as_mut() else {
            return service_error_errno(Error::NoDevice);
        };
        let Some(filesystem) = filesystem.as_ref() else {
            return service_error_errno(Error::NotMounted);
        };
        match filesystem.open_file(device, name) {
            Ok(file) => Some(file),
            Err(fat16::Error::NotFound) => None,
            Err(error) => return service_error_errno(Error::Filesystem(error)),
        }
    };
    if existing_file.is_some_and(|file| {
        state
            .handles
            .iter()
            .any(|handle| handle.process_id != 0 && same_file_entry(&handle.file, &file))
    }) {
        return service_error_errno(Error::Busy);
    }
    let file = {
        let (device, filesystem) = state.device_and_filesystem();
        let Some(device) = device.as_mut() else {
            return service_error_errno(Error::NoDevice);
        };
        let Some(filesystem) = filesystem.as_mut() else {
            return service_error_errno(Error::NotMounted);
        };
        if let Err(error) = filesystem.write_file(device, name, &[]) {
            return service_error_errno(Error::Filesystem(error));
        }
        match filesystem.open_file(device, name) {
            Ok(file) => file,
            Err(error) => return service_error_errno(Error::Filesystem(error)),
        }
    };
    state.handles[slot] = OpenFileHandle {
        process_id,
        mode: HandleMode::Write,
        offset: 0,
        file,
    };
    (slot + 1) as u64
}

pub(crate) fn syscall_create_directory(user_path: u64, path_length: u64) -> u64 {
    let (path, path_length) = match copy_user_name(user_path, path_length) {
        Ok(path) => path,
        Err(code) => return errno(code),
    };
    let Ok(path) = core::str::from_utf8(&path[..path_length]) else {
        return errno(abi_error::INVALID_ARGUMENT);
    };
    match create_directory(path) {
        Ok(()) => 0,
        Err(error) => service_error_errno(error),
    }
}

pub(crate) fn syscall_read_handle(descriptor: u64, user_output: u64, output_capacity: u64) -> u64 {
    let Ok(output_capacity) = usize::try_from(output_capacity) else {
        return errno(abi_error::INVALID_ARGUMENT);
    };
    if output_capacity > MAX_FILE_SIZE {
        return errno(abi_error::INVALID_ARGUMENT);
    }
    let Some(process_id) = crate::scheduler::current_user_process_id() else {
        return errno(abi_error::BAD_DESCRIPTOR);
    };
    let slot = match handle_slot(descriptor) {
        Ok(slot) => slot,
        Err(error) => return service_error_errno(error),
    };
    let mut output = [0; MAX_FILE_SIZE];
    let mut state = FILE_SERVICE.lock();
    let mut handle = state.handles[slot];
    if handle.process_id != process_id || handle.mode != HandleMode::Read {
        return service_error_errno(Error::BadHandle);
    }
    let count = {
        let (device, filesystem) = state.device_and_filesystem();
        let Some(device) = device.as_mut() else {
            return service_error_errno(Error::NoDevice);
        };
        let Some(filesystem) = filesystem.as_ref() else {
            return service_error_errno(Error::NotMounted);
        };
        match filesystem.read_at(
            device,
            &handle.file,
            handle.offset,
            &mut output[..output_capacity],
        ) {
            Ok(count) => count,
            Err(error) => return service_error_errno(Error::Filesystem(error)),
        }
    };
    if crate::scheduler::copy_to_current_user(user_output, &output[..count]).is_err() {
        return errno(abi_error::FAULT);
    }
    handle.offset += count as u32;
    state.handles[slot] = handle;
    count as u64
}

pub(crate) fn syscall_seek_handle(descriptor: u64, offset: u64) -> u64 {
    let Ok(offset) = u32::try_from(offset) else {
        return errno(abi_error::INVALID_ARGUMENT);
    };
    let Some(process_id) = crate::scheduler::current_user_process_id() else {
        return errno(abi_error::BAD_DESCRIPTOR);
    };
    let slot = match handle_slot(descriptor) {
        Ok(slot) => slot,
        Err(error) => return service_error_errno(error),
    };
    let mut state = FILE_SERVICE.lock();
    let mut handle = state.handles[slot];
    if handle.process_id != process_id || handle.mode != HandleMode::Read {
        return service_error_errno(Error::BadHandle);
    }
    if offset > handle.file.size {
        return errno(abi_error::INVALID_ARGUMENT);
    }
    handle.offset = offset;
    state.handles[slot] = handle;
    u64::from(offset)
}

pub(crate) fn syscall_file_size(descriptor: u64) -> u64 {
    let Some(process_id) = crate::scheduler::current_user_process_id() else {
        return errno(abi_error::BAD_DESCRIPTOR);
    };
    let slot = match handle_slot(descriptor) {
        Ok(slot) => slot,
        Err(error) => return service_error_errno(error),
    };
    let state = FILE_SERVICE.lock();
    let handle = state.handles[slot];
    if handle.process_id != process_id {
        return service_error_errno(Error::BadHandle);
    }
    u64::from(handle.file.size)
}

pub(crate) fn syscall_write_handle(
    descriptor: u64,
    user_contents: u64,
    contents_length: u64,
) -> u64 {
    let Ok(contents_length) = usize::try_from(contents_length) else {
        return errno(abi_error::INVALID_ARGUMENT);
    };
    if contents_length > MAX_FILE_SIZE {
        return errno(abi_error::FILE_TOO_LARGE);
    }
    let Some(process_id) = crate::scheduler::current_user_process_id() else {
        return errno(abi_error::BAD_DESCRIPTOR);
    };
    let slot = match handle_slot(descriptor) {
        Ok(slot) => slot,
        Err(error) => return service_error_errno(error),
    };
    let mut contents = [0; MAX_FILE_SIZE];
    if crate::scheduler::copy_from_current_user(user_contents, &mut contents[..contents_length])
        .is_err()
    {
        return errno(abi_error::FAULT);
    }

    let mut state = FILE_SERVICE.lock();
    let mut handle = state.handles[slot];
    if handle.process_id != process_id || handle.mode != HandleMode::Write {
        return service_error_errno(Error::BadHandle);
    }
    let append_result = {
        let (device, filesystem) = state.device_and_filesystem();
        let Some(device) = device.as_mut() else {
            return service_error_errno(Error::NoDevice);
        };
        let Some(filesystem) = filesystem.as_mut() else {
            return service_error_errno(Error::NotMounted);
        };
        filesystem.append_file(device, &mut handle.file, &contents[..contents_length])
    };
    let count = match append_result {
        Ok(count) => count,
        Err(error) => {
            handle.offset = handle.file.size;
            state.handles[slot] = handle;
            return service_error_errno(Error::Filesystem(error));
        }
    };
    handle.offset = handle.file.size;
    state.handles[slot] = handle;
    count as u64
}

pub(crate) fn syscall_close_handle(descriptor: u64) -> u64 {
    let Some(process_id) = crate::scheduler::current_user_process_id() else {
        return errno(abi_error::BAD_DESCRIPTOR);
    };
    let slot = match handle_slot(descriptor) {
        Ok(slot) => slot,
        Err(error) => return service_error_errno(error),
    };
    let mut state = FILE_SERVICE.lock();
    if state.handles[slot].process_id != process_id {
        return service_error_errno(Error::BadHandle);
    }
    state.handles[slot] = OpenFileHandle::EMPTY;
    0
}

fn copy_user_name(user_name: u64, name_length: u64) -> Result<([u8; MAX_FILE_PATH], usize), i64> {
    let name_length = usize::try_from(name_length).map_err(|_| -22)?;
    if name_length == 0 || name_length > MAX_FILE_PATH {
        return Err(-22);
    }
    let mut name = [0; MAX_FILE_PATH];
    crate::scheduler::copy_from_current_user(user_name, &mut name[..name_length])
        .map_err(|_| -14)?;
    Ok((name, name_length))
}

fn reserve_handle_slot(state: &State, process_id: u64) -> Result<usize, Error> {
    let mut process_handles = 0;
    let mut available_slot = None;
    for (index, handle) in state.handles.iter().enumerate() {
        if handle.process_id == process_id {
            process_handles += 1;
        } else if handle.process_id == 0 && available_slot.is_none() {
            available_slot = Some(index);
        }
    }
    if process_handles >= MAX_HANDLES_PER_PROCESS {
        return Err(Error::TooManyOpenFiles);
    }
    available_slot.ok_or(Error::TooManyOpenFiles)
}

fn handle_slot(descriptor: u64) -> Result<usize, Error> {
    let Ok(descriptor) = usize::try_from(descriptor) else {
        return Err(Error::BadHandle);
    };
    if descriptor == 0 || descriptor > MAX_FILE_HANDLES {
        return Err(Error::BadHandle);
    }
    Ok(descriptor - 1)
}

pub(super) fn same_file_entry(left: &FileInfo, right: &FileInfo) -> bool {
    left.directory_sector == right.directory_sector
        && left.directory_offset == right.directory_offset
}

pub(crate) fn syscall_read_file(
    user_name: u64,
    name_length: u64,
    user_output: u64,
    output_capacity: u64,
) -> u64 {
    let Ok(name_length) = usize::try_from(name_length) else {
        return errno(abi_error::INVALID_ARGUMENT);
    };
    let Ok(output_capacity) = usize::try_from(output_capacity) else {
        return errno(abi_error::INVALID_ARGUMENT);
    };
    if name_length == 0 || name_length > MAX_FILE_PATH || output_capacity > MAX_FILE_SIZE {
        return errno(abi_error::INVALID_ARGUMENT);
    }

    let mut name = [0; MAX_FILE_PATH];
    if crate::scheduler::copy_from_current_user(user_name, &mut name[..name_length]).is_err() {
        return errno(abi_error::FAULT);
    }
    let Ok(name) = core::str::from_utf8(&name[..name_length]) else {
        return errno(abi_error::INVALID_ARGUMENT);
    };

    let mut contents = [0; MAX_FILE_SIZE];
    let length = match read_file(name, &mut contents) {
        Ok(length) => length,
        Err(error) => return service_error_errno(error),
    };
    if length > output_capacity {
        return errno(abi_error::BUFFER_TOO_SMALL);
    }
    if crate::scheduler::copy_to_current_user(user_output, &contents[..length]).is_err() {
        return errno(abi_error::FAULT);
    }
    length as u64
}

pub(crate) fn syscall_write_file(
    user_name: u64,
    name_length: u64,
    user_contents: u64,
    contents_length: u64,
) -> u64 {
    let Ok(name_length) = usize::try_from(name_length) else {
        return errno(abi_error::INVALID_ARGUMENT);
    };
    let Ok(contents_length) = usize::try_from(contents_length) else {
        return errno(abi_error::FILE_TOO_LARGE);
    };
    if name_length == 0 || name_length > MAX_FILE_PATH {
        return errno(abi_error::INVALID_ARGUMENT);
    }
    if contents_length > MAX_FILE_SIZE {
        return errno(abi_error::FILE_TOO_LARGE);
    }

    let mut name = [0; MAX_FILE_PATH];
    if crate::scheduler::copy_from_current_user(user_name, &mut name[..name_length]).is_err() {
        return errno(abi_error::FAULT);
    }
    let Ok(name) = core::str::from_utf8(&name[..name_length]) else {
        return errno(abi_error::INVALID_ARGUMENT);
    };
    let mut contents = [0; MAX_FILE_SIZE];
    if crate::scheduler::copy_from_current_user(user_contents, &mut contents[..contents_length])
        .is_err()
    {
        return errno(abi_error::FAULT);
    }

    match write_file(name, &contents[..contents_length]) {
        Ok(()) => 0,
        Err(error) => service_error_errno(error),
    }
}

fn service_error_errno(error: Error) -> u64 {
    let code = match error {
        Error::NoDevice | Error::NotMounted => abi_error::NO_DEVICE,
        Error::Busy => abi_error::BUSY,
        Error::BadHandle => abi_error::BAD_DESCRIPTOR,
        Error::TooManyOpenFiles => abi_error::TOO_MANY_OPEN_FILES,
        Error::Filesystem(fat16::Error::NotFound) => abi_error::NO_ENTRY,
        Error::Filesystem(fat16::Error::NotRegularFile) => abi_error::NOT_REGULAR_FILE,
        Error::Filesystem(fat16::Error::NotDirectory) => abi_error::NOT_DIRECTORY,
        Error::Filesystem(fat16::Error::AlreadyExists) => abi_error::EXISTS,
        Error::Filesystem(fat16::Error::InvalidName) => abi_error::INVALID_ARGUMENT,
        Error::Filesystem(fat16::Error::OutOfMemory) => abi_error::NO_MEMORY,
        Error::Filesystem(fat16::Error::FileTooLarge) => abi_error::FILE_TOO_LARGE,
        Error::Filesystem(fat16::Error::NoSpace | fat16::Error::DirectoryFull) => {
            abi_error::NO_SPACE
        }
        Error::Filesystem(fat16::Error::BufferTooSmall) => abi_error::BUFFER_TOO_SMALL,
        Error::Filesystem(fat16::Error::Device(virtio_blk::Error::ReadOnly)) => {
            abi_error::READ_ONLY
        }
        Error::Filesystem(_) => abi_error::IO,
    };
    errno(code)
}

const fn errno(code: i64) -> u64 {
    code as u64
}
