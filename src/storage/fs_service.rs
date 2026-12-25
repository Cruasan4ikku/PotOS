use core::cell::UnsafeCell;
use core::ops::{Deref, DerefMut};
use core::sync::atomic::{AtomicBool, Ordering};

use os_abi::error as abi_error;
use os_kernel::fat16::{self, DirectoryEntry, Fat16, FileInfo};

use crate::virtio_blk::{self, VirtioBlock};

const MAX_FILE_PATH: usize = fat16::MAX_PATH_LENGTH;
const MAX_FILE_SIZE: usize = 4096;
const MAX_FILE_HANDLES: usize = 32;
const MAX_HANDLES_PER_PROCESS: usize = 8;

pub(crate) type FatError = fat16::Error<virtio_blk::Error>;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum MountState {
    NoDevice,
    Unformatted,
    Mounted { reclaimed_clusters: u32 },
}

pub(crate) enum Error {
    NoDevice,
    NotMounted,
    Busy,
    BadHandle,
    TooManyOpenFiles,
    Filesystem(FatError),
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum HandleMode {
    Read,
    Write,
}

#[derive(Clone, Copy)]
struct OpenFileHandle {
    process_id: u64,
    mode: HandleMode,
    offset: u32,
    file: FileInfo,
}

impl OpenFileHandle {
    const EMPTY: Self = Self {
        process_id: 0,
        mode: HandleMode::Read,
        offset: 0,
        file: FileInfo::EMPTY,
    };
}

struct State {
    device: Option<VirtioBlock>,
    filesystem: Option<Fat16>,
    handles: [OpenFileHandle; MAX_FILE_HANDLES],
}

impl State {
    const fn new() -> Self {
        Self {
            device: None,
            filesystem: None,
            handles: [OpenFileHandle::EMPTY; MAX_FILE_HANDLES],
        }
    }

    fn device_and_filesystem(&mut self) -> (&mut Option<VirtioBlock>, &mut Option<Fat16>) {
        (&mut self.device, &mut self.filesystem)
    }
}

struct FileService {
    locked: AtomicBool,
    state: UnsafeCell<State>,
}

// SAFETY: the lock serializes state access and disables same-CPU preemption.
unsafe impl Sync for FileService {}

impl FileService {
    const fn new() -> Self {
        Self {
            locked: AtomicBool::new(false),
            state: UnsafeCell::new(State::new()),
        }
    }

    fn lock(&self) -> FileServiceGuard<'_> {
        let interrupts_enabled = crate::arch::x86_64::disable_interrupts();
        while self
            .locked
            .compare_exchange_weak(false, true, Ordering::Acquire, Ordering::Relaxed)
            .is_err()
        {
            core::hint::spin_loop();
        }
        FileServiceGuard {
            service: self,
            interrupts_enabled,
        }
    }
}

struct FileServiceGuard<'a> {
    service: &'a FileService,
    interrupts_enabled: bool,
}

impl Deref for FileServiceGuard<'_> {
    type Target = State;

    fn deref(&self) -> &Self::Target {
        unsafe { &*self.service.state.get() }
    }
}

impl DerefMut for FileServiceGuard<'_> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        unsafe { &mut *self.service.state.get() }
    }
}

impl Drop for FileServiceGuard<'_> {
    fn drop(&mut self) {
        self.service.locked.store(false, Ordering::Release);
        crate::arch::x86_64::restore_interrupts(self.interrupts_enabled);
    }
}

static FILE_SERVICE: FileService = FileService::new();

#[path = "fs_service/syscalls.rs"]
mod syscalls;
use syscalls::same_file_entry;
pub(crate) use syscalls::{
    close_process, syscall_close_handle, syscall_create_directory, syscall_create_file,
    syscall_file_size, syscall_open_read, syscall_read_file, syscall_read_handle,
    syscall_seek_handle, syscall_write_file, syscall_write_handle,
};

pub(crate) fn initialize(device: Option<VirtioBlock>) -> Result<MountState, FatError> {
    let mut state = FILE_SERVICE.lock();
    state.device = device;
    state.filesystem = None;
    state.handles.fill(OpenFileHandle::EMPTY);
    let Some(device) = state.device.as_mut() else {
        return Ok(MountState::NoDevice);
    };

    match Fat16::mount(device) {
        Ok(filesystem) => {
            let reclaimed_clusters = filesystem.reclaimed_clusters();
            state.filesystem = Some(filesystem);
            Ok(MountState::Mounted { reclaimed_clusters })
        }
        Err(fat16::Error::Unformatted) => Ok(MountState::Unformatted),
        Err(error) => Err(error),
    }
}

pub(crate) fn device_info() -> Option<(u64, bool)> {
    let state = FILE_SERVICE.lock();
    state
        .device
        .as_ref()
        .map(|device| (device.capacity_sectors(), device.read_only()))
}

pub(crate) fn disk_usage() -> Result<(u64, u64), Error> {
    let mut state = FILE_SERVICE.lock();
    let (device, filesystem) = state.device_and_filesystem();
    let Some(device) = device.as_mut() else {
        return Err(Error::NoDevice);
    };
    let Some(filesystem) = filesystem.as_ref() else {
        return Err(Error::NotMounted);
    };
    filesystem.space_usage(device).map_err(Error::Filesystem)
}

pub(crate) fn format() -> Result<(), Error> {
    let mut state = FILE_SERVICE.lock();
    if state.handles.iter().any(|handle| handle.process_id != 0) {
        return Err(Error::Busy);
    }
    state.filesystem = None;
    let Some(device) = state.device.as_mut() else {
        return Err(Error::NoDevice);
    };
    Fat16::format(device).map_err(Error::Filesystem)?;
    let filesystem = Fat16::mount(device).map_err(Error::Filesystem)?;
    state.filesystem = Some(filesystem);
    Ok(())
}

pub(crate) fn list_files(path: &str, mut visit: impl FnMut(DirectoryEntry)) -> Result<(), Error> {
    let mut state = FILE_SERVICE.lock();
    let (device, filesystem) = state.device_and_filesystem();
    let Some(device) = device.as_mut() else {
        return Err(Error::NoDevice);
    };
    let Some(filesystem) = filesystem.as_ref() else {
        return Err(Error::NotMounted);
    };
    filesystem
        .list_files(device, path, &mut visit)
        .map_err(Error::Filesystem)
}

pub(crate) fn file_size(path: &str) -> Result<u32, Error> {
    let mut state = FILE_SERVICE.lock();
    let (device, filesystem) = state.device_and_filesystem();
    let Some(device) = device.as_mut() else {
        return Err(Error::NoDevice);
    };
    let Some(filesystem) = filesystem.as_ref() else {
        return Err(Error::NotMounted);
    };
    filesystem
        .open_file(device, path)
        .map(|file| file.size)
        .map_err(Error::Filesystem)
}

pub(crate) fn create_file(path: &str) -> Result<(), Error> {
    let mut state = FILE_SERVICE.lock();
    {
        let (device, filesystem) = state.device_and_filesystem();
        let Some(device) = device.as_mut() else {
            return Err(Error::NoDevice);
        };
        let Some(filesystem) = filesystem.as_ref() else {
            return Err(Error::NotMounted);
        };
        match filesystem.open_file(device, path) {
            Ok(_) => return Err(Error::Filesystem(fat16::Error::AlreadyExists)),
            Err(fat16::Error::NotFound) => {}
            Err(error) => return Err(Error::Filesystem(error)),
        }
    }

    let (device, filesystem) = state.device_and_filesystem();
    let Some(device) = device.as_mut() else {
        return Err(Error::NoDevice);
    };
    let Some(filesystem) = filesystem.as_mut() else {
        return Err(Error::NotMounted);
    };
    filesystem
        .write_file(device, path, &[])
        .map_err(Error::Filesystem)
}

pub(crate) fn create_directory(path: &str) -> Result<(), Error> {
    let mut state = FILE_SERVICE.lock();
    let (device, filesystem) = state.device_and_filesystem();
    let Some(device) = device.as_mut() else {
        return Err(Error::NoDevice);
    };
    let Some(filesystem) = filesystem.as_mut() else {
        return Err(Error::NotMounted);
    };
    filesystem
        .create_directory(device, path)
        .map_err(Error::Filesystem)
}

pub(crate) fn delete_file(path: &str) -> Result<(), Error> {
    let mut state = FILE_SERVICE.lock();
    let file = {
        let (device, filesystem) = state.device_and_filesystem();
        let Some(device) = device.as_mut() else {
            return Err(Error::NoDevice);
        };
        let Some(filesystem) = filesystem.as_ref() else {
            return Err(Error::NotMounted);
        };
        filesystem
            .open_file(device, path)
            .map_err(Error::Filesystem)?
    };
    if state
        .handles
        .iter()
        .any(|handle| handle.process_id != 0 && same_file_entry(&handle.file, &file))
    {
        return Err(Error::Busy);
    }
    let (device, filesystem) = state.device_and_filesystem();
    let Some(device) = device.as_mut() else {
        return Err(Error::NoDevice);
    };
    let Some(filesystem) = filesystem.as_mut() else {
        return Err(Error::NotMounted);
    };
    filesystem
        .delete_file(device, path)
        .map_err(Error::Filesystem)
}

pub(crate) fn rename_file(source: &str, destination: &str) -> Result<(), Error> {
    let mut state = FILE_SERVICE.lock();
    let file = {
        let (device, filesystem) = state.device_and_filesystem();
        let Some(device) = device.as_mut() else {
            return Err(Error::NoDevice);
        };
        let Some(filesystem) = filesystem.as_ref() else {
            return Err(Error::NotMounted);
        };
        filesystem
            .open_file(device, source)
            .map_err(Error::Filesystem)?
    };
    if state
        .handles
        .iter()
        .any(|handle| handle.process_id != 0 && same_file_entry(&handle.file, &file))
    {
        return Err(Error::Busy);
    }
    let (device, filesystem) = state.device_and_filesystem();
    let Some(device) = device.as_mut() else {
        return Err(Error::NoDevice);
    };
    let Some(filesystem) = filesystem.as_mut() else {
        return Err(Error::NotMounted);
    };
    filesystem
        .rename_file(device, source, destination)
        .map_err(Error::Filesystem)
}

pub(crate) fn read_file(name: &str, output: &mut [u8]) -> Result<usize, Error> {
    let mut state = FILE_SERVICE.lock();
    let file = {
        let (device, filesystem) = state.device_and_filesystem();
        let Some(device) = device.as_mut() else {
            return Err(Error::NoDevice);
        };
        let Some(filesystem) = filesystem.as_ref() else {
            return Err(Error::NotMounted);
        };
        filesystem
            .open_file(device, name)
            .map_err(Error::Filesystem)?
    };
    if state.handles.iter().any(|handle| {
        handle.process_id != 0
            && same_file_entry(&handle.file, &file)
            && handle.mode == HandleMode::Write
    }) {
        return Err(Error::Busy);
    }
    let (device, filesystem) = state.device_and_filesystem();
    let Some(device) = device.as_mut() else {
        return Err(Error::NoDevice);
    };
    let Some(filesystem) = filesystem.as_ref() else {
        return Err(Error::NotMounted);
    };
    filesystem
        .read_file(device, name, output)
        .map_err(Error::Filesystem)
}

pub(crate) fn write_file(name: &str, contents: &[u8]) -> Result<(), Error> {
    let mut state = FILE_SERVICE.lock();
    let existing_file = {
        let (device, filesystem) = state.device_and_filesystem();
        let Some(device) = device.as_mut() else {
            return Err(Error::NoDevice);
        };
        let Some(filesystem) = filesystem.as_ref() else {
            return Err(Error::NotMounted);
        };
        match filesystem.open_file(device, name) {
            Ok(file) => Some(file),
            Err(fat16::Error::NotFound) => None,
            Err(error) => return Err(Error::Filesystem(error)),
        }
    };
    if existing_file.is_some_and(|file| {
        state
            .handles
            .iter()
            .any(|handle| handle.process_id != 0 && same_file_entry(&handle.file, &file))
    }) {
        return Err(Error::Busy);
    }
    let (device, filesystem) = state.device_and_filesystem();
    let Some(device) = device.as_mut() else {
        return Err(Error::NoDevice);
    };
    let Some(filesystem) = filesystem.as_mut() else {
        return Err(Error::NotMounted);
    };
    filesystem
        .write_file(device, name, contents)
        .map_err(Error::Filesystem)
}
