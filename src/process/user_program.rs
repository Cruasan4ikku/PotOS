use core::sync::atomic::{AtomicPtr, AtomicUsize, Ordering};

use os_kernel::address_space;
use os_kernel::elf::{self, ElfImage};
use os_kernel::initramfs;
use os_kernel::memory;

use crate::{arch, current_hhdm_offset, platform, scheduler, serial};

static INITRAMFS_POINTER: AtomicPtr<u8> = AtomicPtr::new(core::ptr::null_mut());
static INITRAMFS_LENGTH: AtomicUsize = AtomicUsize::new(0);

pub(crate) const DEFAULT_USER_PROGRAM_PATH: &str = "bin/hello-user.elf";
const USER_STACK_TOP: u64 = 0x0000_7FFF_FF00_0000;
const USER_STACK_PAGES: usize = 4;
const USER_ARGUMENT_CAPACITY: usize = 16;
const USER_ARGUMENT_STACK_RESERVE: u64 = 2048;

#[derive(Clone, Copy)]
pub(crate) enum UserProgramError {
    NotLoaded,
    Initramfs(initramfs::Error),
    Elf(elf::Error),
    AllocatorUnavailable,
    Scheduler(scheduler::Error),
    ReclaimQueueFull,
    ReclaimFailed,
    ArgumentsTooLarge,
}

pub(crate) fn set_initramfs_archive(archive: &'static [u8]) {
    INITRAMFS_LENGTH.store(archive.len(), Ordering::Relaxed);
    INITRAMFS_POINTER.store(archive.as_ptr() as *mut u8, Ordering::Release);
}

pub(crate) fn launch_user_program(path: &str) -> Result<u64, UserProgramError> {
    launch_user_program_with_args(path, &[])
}

pub(crate) fn launch_user_program_with_args(
    path: &str,
    arguments: &[&str],
) -> Result<u64, UserProgramError> {
    validate_arguments(Some(path), arguments)?;
    let archive = initramfs_archive()?;
    let elf_bytes = initramfs::find_file(archive, path).map_err(UserProgramError::Initramfs)?;
    launch_user_program_with_bytes_and_args(archive, elf_bytes, Some(path), arguments)
}

pub(crate) fn launch_user_program_from_fat16(
    path: &str,
    elf_bytes: &[u8],
) -> Result<u64, UserProgramError> {
    validate_arguments(Some(path), &[])?;
    launch_user_program_with_bytes_and_args(initramfs_archive()?, elf_bytes, Some(path), &[])
}

pub(crate) fn launch_user_program_from_bytes(
    archive: &'static [u8],
    elf_bytes: &'static [u8],
) -> Result<u64, UserProgramError> {
    launch_user_program_with_bytes_and_args(archive, elf_bytes, None, &[])
}

fn launch_user_program_with_bytes_and_args(
    archive: &'static [u8],
    elf_bytes: &[u8],
    executable_path: Option<&str>,
    arguments: &[&str],
) -> Result<u64, UserProgramError> {
    let image = ElfImage::parse(elf_bytes).map_err(UserProgramError::Elf)?;
    let shared_object = match image.needed_library_name().map_err(UserProgramError::Elf)? {
        Some(name) => {
            let mut path_buffer = [0; 68];
            let path = shared_object_path(name, &mut path_buffer).map_err(UserProgramError::Elf)?;
            let bytes = initramfs::find_file(archive, path).map_err(UserProgramError::Initramfs)?;
            let shared_object =
                ElfImage::parse_shared_object(bytes).map_err(UserProgramError::Elf)?;
            if shared_object.soname().map_err(UserProgramError::Elf)? != Some(name) {
                return Err(UserProgramError::Elf(elf::Error::InvalidSharedObject));
            }
            Some(shared_object)
        }
        None => None,
    };
    let process_image_pages = image
        .image_page_count()
        .checked_add(shared_object.as_ref().map_or(0, ElfImage::image_page_count))
        .ok_or(UserProgramError::Elf(elf::Error::TooManyImagePages))?;
    if process_image_pages > elf::MAX_PROCESS_IMAGE_PAGES {
        return Err(UserProgramError::Elf(elf::Error::TooManyImagePages));
    }
    if !scheduler::can_defer_address_space_reclaim(0) {
        return Err(UserProgramError::ReclaimQueueFull);
    }
    serial::write_str("ELF: validated ");
    serial::write_decimal(image.segment_count() as u64);
    serial::write_str(" PT_LOAD segments with W^X enforced; ");
    if image.is_position_independent() {
        serial::write_str("PIE entry ");
    } else {
        serial::write_str("entry ");
    }
    serial::write_hex(image.entry());
    serial::write_str("\r\n");

    let load_result = memory::with_global_allocator(|allocator| {
        let mut address_space =
            match address_space::AddressSpace::new(allocator, current_hhdm_offset()) {
                Ok(address_space) => address_space,
                Err(error) => return Err((elf::Error::AddressSpace(error), None, false)),
            };
        let result = (|| {
            image.load_segments_into(&mut address_space, allocator)?;
            if let Some(shared_object) = &shared_object {
                shared_object.load_segments_into(&mut address_space, allocator)?;
                shared_object.apply_relocations(&mut address_space, None)?;
            }
            image.apply_relocations(&mut address_space, shared_object.as_ref())?;
            for page_index in 0..USER_STACK_PAGES {
                let page = USER_STACK_TOP - (page_index as u64 + 1) * memory::PAGE_SIZE;
                address_space
                    .allocate_user_page(allocator, page, address_space::UserPageFlags::Writable)
                    .map_err(elf::Error::AddressSpace)?;
            }
            let (argument_count, argument_vector) =
                write_user_arguments(&address_space, executable_path, arguments)
                    .map_err(elf::Error::AddressSpace)?;
            Ok((argument_count, argument_vector))
        })();
        match result {
            Ok((argument_count, argument_vector)) => Ok((
                address_space,
                image.entry() as usize,
                (USER_STACK_TOP - USER_ARGUMENT_STACK_RESERVE - 8) as usize,
                argument_count,
                argument_vector,
            )),
            Err(error) => match address_space.destroy(allocator) {
                Ok(true) => Err((error, None, false)),
                Ok(false) => Err((error, Some(address_space), false)),
                Err(cleanup_error) => Err((
                    elf::Error::AddressSpace(cleanup_error),
                    Some(address_space),
                    true,
                )),
            },
        }
    })
    .map_err(|_| UserProgramError::AllocatorUnavailable)?;
    let (address_space, user_entry, user_stack, argument_count, argument_vector) = match load_result
    {
        Ok(loaded) => loaded,
        Err((error, deferred_address_space, cleanup_failed)) => {
            if let Some(address_space) = deferred_address_space {
                if scheduler::defer_address_space_reclaim(0, address_space).is_err() {
                    serial::write_str(
                        "Process: failed to retain partially loaded address space\r\n",
                    );
                    arch::x86_64::halt();
                }
                serial::write_str("Process: partial address-space cleanup deferred\r\n");
            }
            return Err(if cleanup_failed {
                UserProgramError::ReclaimFailed
            } else {
                UserProgramError::Elf(error)
            });
        }
    };

    let cpu_index = scheduler::choose_user_task_cpu();
    let process_id = match scheduler::install_user_task(
        cpu_index,
        address_space,
        user_entry,
        user_stack,
        argument_count,
        argument_vector,
    ) {
        Ok(process_id) => process_id,
        Err((error, mut address_space)) => {
            let cleanup_result =
                memory::with_global_allocator(|allocator| address_space.destroy(allocator));
            let (completed, failed) = match cleanup_result {
                Ok(Ok(true)) => (true, false),
                Ok(Ok(false)) => (false, false),
                Ok(Err(_)) | Err(_) => (false, true),
            };
            if !completed {
                if scheduler::defer_address_space_reclaim(0, address_space).is_err() {
                    serial::write_str("Process: failed to retain rejected address space\r\n");
                    arch::x86_64::halt();
                }
                serial::write_str("Process: rejected address-space cleanup deferred\r\n");
            }
            if failed {
                return Err(UserProgramError::ReclaimFailed);
            }
            return Err(UserProgramError::Scheduler(error));
        }
    };

    let mut output = serial::writer();
    output.write_str("Process: isolated user task installed on ");
    if cpu_index == 0 {
        output.write_str("BSP");
    } else {
        output.write_str("CPU ");
        output.write_decimal(cpu_index as u64);
    }
    output.write_str("; pid=");
    output.write_decimal(process_id);
    output.write_str(" active=");
    output.write_decimal(scheduler::active_user_task_count(cpu_index) as u64);
    output.write_str("\r\n");
    Ok(process_id)
}

fn initramfs_archive() -> Result<&'static [u8], UserProgramError> {
    let pointer = INITRAMFS_POINTER.load(Ordering::Acquire);
    let length = INITRAMFS_LENGTH.load(Ordering::Relaxed);
    if pointer.is_null() || length == 0 {
        return Err(UserProgramError::NotLoaded);
    }

    // Limine keeps module memory resident for the kernel lifetime.
    Ok(unsafe { core::slice::from_raw_parts(pointer, length) })
}

fn shared_object_path<'path>(
    name: &[u8],
    path_buffer: &'path mut [u8; 68],
) -> Result<&'path str, elf::Error> {
    elf::validate_library_name(name)?;
    path_buffer[..4].copy_from_slice(b"lib/");
    path_buffer[4..4 + name.len()].copy_from_slice(name);
    core::str::from_utf8(&path_buffer[..4 + name.len()])
        .map_err(|_| elf::Error::InvalidDependencyName)
}

pub(crate) fn report_user_program_error(error: UserProgramError) {
    match error {
        UserProgramError::NotLoaded => {
            serial::write_str("Process: no initramfs program is available\r\n")
        }
        UserProgramError::Initramfs(error) => platform::report_initramfs_error(error),
        UserProgramError::Elf(error) => platform::report_elf_error(error),
        UserProgramError::AllocatorUnavailable => {
            serial::write_str("Process: global frame allocator is unavailable\r\n")
        }
        UserProgramError::Scheduler(scheduler::Error::UserTaskTableFull) => {
            serial::write_str("Process: user-task table is full\r\n")
        }
        UserProgramError::Scheduler(scheduler::Error::ProcessTableFull) => {
            serial::write_str("Process: process table is full; wait for or reap a process\r\n")
        }
        UserProgramError::Scheduler(scheduler::Error::ProcessIdExhausted) => {
            serial::write_str("Process: process ID space is exhausted\r\n")
        }
        UserProgramError::Scheduler(_) => {
            serial::write_str("Process: scheduler rejected the user task\r\n")
        }
        UserProgramError::ReclaimQueueFull => {
            serial::write_str("Process: deferred address-space cleanup queue is full\r\n")
        }
        UserProgramError::ReclaimFailed => {
            serial::write_str("Process: address-space cleanup failed; ownership retained\r\n")
        }
        UserProgramError::ArgumentsTooLarge => {
            serial::write_str("Process: argument list exceeds the supported limit\r\n")
        }
    }
}

fn validate_arguments(
    executable_path: Option<&str>,
    arguments: &[&str],
) -> Result<(), UserProgramError> {
    let count = arguments.len() + usize::from(executable_path.is_some());
    let bytes = arguments
        .iter()
        .map(|argument| argument.len() + 1)
        .sum::<usize>()
        + executable_path.map_or(0, |path| path.len() + 1);
    if count > USER_ARGUMENT_CAPACITY
        || bytes + (count + 1) * core::mem::size_of::<u64>() > USER_ARGUMENT_STACK_RESERVE as usize
    {
        return Err(UserProgramError::ArgumentsTooLarge);
    }
    Ok(())
}

fn write_user_arguments(
    address_space: &address_space::AddressSpace,
    executable_path: Option<&str>,
    arguments: &[&str],
) -> Result<(usize, usize), address_space::Error> {
    let mut pointers = [0_u64; USER_ARGUMENT_CAPACITY + 1];
    let mut count = 0;
    let mut cursor = USER_STACK_TOP;
    for argument in executable_path.into_iter().chain(arguments.iter().copied()) {
        cursor -= (argument.len() + 1) as u64;
        address_space.copy_to_user(cursor, argument.as_bytes())?;
        address_space.copy_to_user(cursor + argument.len() as u64, &[0])?;
        pointers[count] = cursor;
        count += 1;
    }

    let vector_size = (count + 1) * core::mem::size_of::<u64>();
    cursor = (cursor - vector_size as u64) & !7;
    let mut vector_bytes = [0_u8; (USER_ARGUMENT_CAPACITY + 1) * core::mem::size_of::<u64>()];
    for (index, pointer) in pointers[..=count].iter().enumerate() {
        let start = index * core::mem::size_of::<u64>();
        vector_bytes[start..start + 8].copy_from_slice(&pointer.to_ne_bytes());
    }
    address_space.copy_to_user(cursor, &vector_bytes[..vector_size])?;
    Ok((count, cursor as usize))
}
