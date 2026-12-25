const HEADER_SIZE: usize = 110;
const MAX_ENTRIES: usize = 1024;
const MAX_NAME_SIZE: usize = 4096;
pub const MAX_ARCHIVE_SIZE: usize = 16 * 1024 * 1024;
const MAX_FILE_SIZE: usize = 16 * 1024 * 1024;
const S_IFMT: u32 = 0xF000;
const S_IFREG: u32 = 0x8000;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    MalformedArchive,
    FileNotFound,
    DuplicateFile,
    NotRegularFile,
    ArchiveTooLarge,
    FileTooLarge,
    BadChecksum,
}

pub fn find_file<'archive>(archive: &'archive [u8], path: &str) -> Result<&'archive [u8], Error> {
    if archive.len() > MAX_ARCHIVE_SIZE {
        return Err(Error::ArchiveTooLarge);
    }
    let target = path.as_bytes();
    let mut offset: usize = 0;
    let mut found = None;

    for _ in 0..MAX_ENTRIES {
        let header_end = offset
            .checked_add(HEADER_SIZE)
            .filter(|end| *end <= archive.len())
            .ok_or(Error::MalformedArchive)?;
        let header = &archive[offset..header_end];
        let crc_format = match &header[..6] {
            b"070701" => false,
            b"070702" => true,
            _ => return Err(Error::MalformedArchive),
        };
        let mut fields = [0; 13];
        for (index, field) in fields.iter_mut().enumerate() {
            let start = 6 + index * 8;
            *field = parse_hex_u32(&header[start..start + 8])?;
        }
        if !crc_format && fields[12] != 0 {
            return Err(Error::MalformedArchive);
        }

        let file_size = usize::try_from(fields[6]).map_err(|_| Error::FileTooLarge)?;
        if file_size > MAX_FILE_SIZE {
            return Err(Error::FileTooLarge);
        }
        let name_size = usize::try_from(fields[11]).map_err(|_| Error::MalformedArchive)?;
        if name_size == 0 || name_size > MAX_NAME_SIZE {
            return Err(Error::MalformedArchive);
        }
        let name_start = header_end;
        let name_end = name_start
            .checked_add(name_size)
            .filter(|end| *end <= archive.len())
            .ok_or(Error::MalformedArchive)?;
        let name_with_nul = &archive[name_start..name_end];
        if name_with_nul.last() != Some(&0) || name_with_nul[..name_size - 1].contains(&0) {
            return Err(Error::MalformedArchive);
        }
        let name = &name_with_nul[..name_size - 1];
        let data_start = align_up_4(name_end).ok_or(Error::MalformedArchive)?;
        let data_end = data_start
            .checked_add(file_size)
            .filter(|end| *end <= archive.len())
            .ok_or(Error::MalformedArchive)?;
        let next_entry = align_up_4(data_end).ok_or(Error::MalformedArchive)?;
        if next_entry > archive.len() {
            return Err(Error::MalformedArchive);
        }
        let data = &archive[data_start..data_end];
        if crc_format
            && data
                .iter()
                .fold(0u32, |sum, byte| sum.wrapping_add(u32::from(*byte)))
                != fields[12]
        {
            return Err(Error::BadChecksum);
        }

        if name == b"TRAILER!!!" {
            if file_size != 0 {
                return Err(Error::MalformedArchive);
            }
            return found.ok_or(Error::FileNotFound);
        }

        if name == target {
            if found.is_some() {
                return Err(Error::DuplicateFile);
            }
            if fields[1] & S_IFMT != S_IFREG {
                return Err(Error::NotRegularFile);
            }
            found = Some(data);
        }

        offset = next_entry;
    }

    Err(Error::MalformedArchive)
}

fn parse_hex_u32(bytes: &[u8]) -> Result<u32, Error> {
    let mut value = 0u32;
    for byte in bytes {
        let digit = match byte {
            b'0'..=b'9' => u32::from(*byte - b'0'),
            b'a'..=b'f' => u32::from(*byte - b'a' + 10),
            b'A'..=b'F' => u32::from(*byte - b'A' + 10),
            _ => return Err(Error::MalformedArchive),
        };
        value = value
            .checked_mul(16)
            .and_then(|value| value.checked_add(digit))
            .ok_or(Error::MalformedArchive)?;
    }
    Ok(value)
}

fn align_up_4(value: usize) -> Option<usize> {
    value.checked_add(3).map(|value| value & !3)
}

#[cfg(test)]
mod tests {
    use super::{Error, find_file};
    use std::{format, vec::Vec};

    fn append_entry(archive: &mut Vec<u8>, path: &str, mode: u32, data: &[u8]) {
        let name = format!("{path}\0");
        let checksum = data
            .iter()
            .fold(0u32, |sum, byte| sum.wrapping_add(u32::from(*byte)));
        let fields = [
            1,
            mode,
            0,
            0,
            1,
            0,
            data.len() as u32,
            0,
            0,
            0,
            0,
            name.len() as u32,
            checksum,
        ];
        archive.extend_from_slice(b"070702");
        for field in fields {
            archive.extend_from_slice(format!("{field:08x}").as_bytes());
        }
        archive.extend_from_slice(name.as_bytes());
        while archive.len() % 4 != 0 {
            archive.push(0);
        }
        archive.extend_from_slice(data);
        while archive.len() % 4 != 0 {
            archive.push(0);
        }
    }

    fn archive_with_file(path: &str, mode: u32, data: &[u8]) -> Vec<u8> {
        let mut archive = Vec::new();
        append_entry(&mut archive, path, mode, data);
        append_entry(&mut archive, "TRAILER!!!", 0, &[]);
        archive
    }

    #[test]
    fn finds_regular_file_and_checks_crc() {
        let archive = archive_with_file("bin/app.elf", 0x81A4, b"ELF");
        assert_eq!(find_file(&archive, "bin/app.elf"), Ok(&b"ELF"[..]));
    }

    #[test]
    fn rejects_non_regular_entries_and_missing_files() {
        let directory = archive_with_file("bin/app.elf", 0x41ED, b"");
        assert_eq!(
            find_file(&directory, "bin/app.elf"),
            Err(Error::NotRegularFile)
        );

        let archive = archive_with_file("bin/other.elf", 0x81A4, b"ELF");
        assert_eq!(find_file(&archive, "bin/app.elf"), Err(Error::FileNotFound));
    }

    #[test]
    fn rejects_duplicate_paths() {
        let mut archive = Vec::new();
        append_entry(&mut archive, "bin/app.elf", 0x81A4, b"one");
        append_entry(&mut archive, "bin/app.elf", 0x81A4, b"two");
        append_entry(&mut archive, "TRAILER!!!", 0, &[]);
        assert_eq!(
            find_file(&archive, "bin/app.elf"),
            Err(Error::DuplicateFile)
        );
    }

    #[test]
    fn checks_crc_for_unrequested_entries() {
        let mut archive = Vec::new();
        append_entry(&mut archive, "bin/other.elf", 0x81A4, b"other");
        append_entry(&mut archive, "bin/app.elf", 0x81A4, b"ELF");
        append_entry(&mut archive, "TRAILER!!!", 0, &[]);
        archive[102] = b'1';
        assert_eq!(find_file(&archive, "bin/app.elf"), Err(Error::BadChecksum));
    }

    #[test]
    fn rejects_truncated_and_corrupt_archives() {
        let mut archive = archive_with_file("bin/app.elf", 0x81A4, b"ELF");
        assert_eq!(
            find_file(&archive[..125], "bin/app.elf"),
            Err(Error::MalformedArchive)
        );

        archive[124] ^= 0x1;
        assert_eq!(find_file(&archive, "bin/app.elf"), Err(Error::BadChecksum));
    }
}
