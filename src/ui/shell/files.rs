use super::*;

pub(super) fn read_text_file(name: &str) {
    let mut buffer = [0; FILE_BUFFER_CAPACITY];
    match crate::fs_service::read_file(name, &mut buffer) {
        Ok(length) => {
            for byte in &buffer[..length] {
                if byte.is_ascii_graphic() || *byte == b' ' || *byte == b'\r' || *byte == b'\n' {
                    serial::write_byte(*byte);
                } else {
                    serial::write_byte(b'.');
                }
            }
            if length == 0 || buffer[length - 1] != b'\n' {
                serial::write_str("\r\n");
            }
        }
        Err(error) => report_filesystem_service_error(error),
    }
}

pub(super) fn write_text_file(name: &str, contents: &[u8]) {
    match crate::fs_service::write_file(name, contents) {
        Ok(()) => serial::write_str("Filesystem: file written\r\n"),
        Err(error) => report_filesystem_service_error(error),
    }
}

pub(super) fn list_directory(path: &str) {
    match crate::fs_service::list_files(path, print_directory_entry) {
        Ok(()) => {}
        Err(error) => report_filesystem_service_error(error),
    }
}

pub(super) fn report_filesystem_service_error(error: crate::fs_service::Error) {
    match error {
        crate::fs_service::Error::NoDevice => {
            serial::write_str("Filesystem: no VirtIO block device\r\n")
        }
        crate::fs_service::Error::NotMounted => {
            serial::write_str("Filesystem: not mounted; use `format yes`\r\n")
        }
        crate::fs_service::Error::Busy => serial::write_str("Filesystem: file is in use\r\n"),
        crate::fs_service::Error::BadHandle => {
            serial::write_str("Filesystem: invalid file handle\r\n")
        }
        crate::fs_service::Error::TooManyOpenFiles => {
            serial::write_str("Filesystem: too many open files\r\n")
        }
        crate::fs_service::Error::Filesystem(error) => crate::report_fat16_error(error),
    }
}

pub(super) fn print_directory_entry(entry: fat16::DirectoryEntry) {
    let base_length = entry.name[..8]
        .iter()
        .position(|byte| *byte == b' ')
        .unwrap_or(8);
    let extension_length = entry.name[8..]
        .iter()
        .position(|byte| *byte == b' ')
        .unwrap_or(3);
    for byte in &entry.name[..base_length] {
        serial::write_byte(if byte.is_ascii_graphic() { *byte } else { b'?' });
    }
    if extension_length != 0 {
        serial::write_byte(b'.');
        for byte in &entry.name[8..8 + extension_length] {
            serial::write_byte(if byte.is_ascii_graphic() { *byte } else { b'?' });
        }
    }
    if entry.is_directory {
        serial::write_str("/ directory\r\n");
        return;
    }
    serial::write_str(" ");
    serial::write_decimal(u64::from(entry.size));
    serial::write_str(" bytes\r\n");
}

pub(super) fn print_disk() {
    let Some((capacity_sectors, read_only)) = crate::fs_service::device_info() else {
        serial::write_str("Disk: no VirtIO block device\r\n");
        return;
    };

    serial::write_str("Disk: VirtIO block sectors=");
    serial::write_decimal(capacity_sectors);
    serial::write_str(" capacity=");
    serial::write_decimal(capacity_sectors / 2048);
    serial::write_str(" MiB mode=");
    serial::write_str(if read_only {
        "read-only\r\n"
    } else {
        "read-write\r\n"
    });
}
