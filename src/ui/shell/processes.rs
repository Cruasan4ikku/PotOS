use super::*;
use alloc::vec::Vec;

const MAX_FAT16_EXECUTABLE_SIZE: usize = 8 * 1024 * 1024;

pub(super) fn run_user_program(path: &str, arguments: &[&str]) {
    if let Err(error) = crate::launch_user_program_with_args(path, arguments) {
        crate::report_user_program_error(error);
    }
}

pub(super) fn run_user_program_from_fat16(path: &str) {
    let size = match crate::fs_service::file_size(path) {
        Ok(size) => size as usize,
        Err(error) => {
            report_filesystem_service_error(error);
            return;
        }
    };
    if size > MAX_FAT16_EXECUTABLE_SIZE {
        serial::write_str("Process: FAT16 executable exceeds the 8 MiB limit\r\n");
        return;
    }

    let mut bytes = Vec::new();
    if bytes.try_reserve_exact(size).is_err() {
        serial::write_str("Process: not enough memory to load FAT16 executable\r\n");
        return;
    }
    bytes.resize(size, 0);
    match crate::fs_service::read_file(path, &mut bytes) {
        Ok(length) if length == size => {}
        Ok(_) => {
            serial::write_str("Process: executable changed while it was being read\r\n");
            return;
        }
        Err(error) => {
            report_filesystem_service_error(error);
            return;
        }
    }

    if let Err(error) = crate::launch_user_program_from_fat16(path, &bytes) {
        crate::report_user_program_error(error);
    }
}

pub(super) fn wait_for_user_process(process_id: u64) -> Result<i64, ()> {
    loop {
        reap_exited_user_tasks(0);
        match crate::scheduler::user_process_state(process_id) {
            Some(crate::scheduler::UserProcessState::Exited(_)) => {
                return crate::scheduler::take_process_exit_status(process_id).ok_or(());
            }
            Some(_) => unsafe {
                asm!("hlt", options(nomem, nostack));
            },
            None => return Err(()),
        }
    }
}

pub(super) fn print_user_processes() {
    let mut output = serial::writer();
    output.write_str("PID STATE\r\n");
    let processes = crate::scheduler::user_processes();
    let mut found = false;
    for process in processes.into_iter().flatten() {
        found = true;
        output.write_decimal(process.pid);
        output.write_byte(b' ');
        match process.state {
            crate::scheduler::UserProcessState::Ready => output.write_str("ready"),
            crate::scheduler::UserProcessState::Running => output.write_str("running"),
            crate::scheduler::UserProcessState::Sleeping => output.write_str("sleeping"),
            crate::scheduler::UserProcessState::Exited(status) => {
                output.write_str("exited ");
                write_signed_decimal(&mut output, status);
            }
        }
        output.write_str(" cpu=");
        output.write_decimal(process.cpu_index as u64);
        output.write_str("\r\n");
    }
    if !found {
        output.write_str("(no user processes)\r\n");
    }
}

pub(super) fn write_signed_decimal(output: &mut serial::Writer, value: i64) {
    if value < 0 {
        output.write_byte(b'-');
        output.write_decimal(value.unsigned_abs());
    } else {
        output.write_decimal(value as u64);
    }
}
