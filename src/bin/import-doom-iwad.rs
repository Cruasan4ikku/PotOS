use std::env;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::Path;

use os_kernel::fat16::{self, BlockDevice, Fat16};

const SECTOR_SIZE: usize = 512;

struct ImageBlockDevice {
    file: File,
    sectors: u64,
}

impl ImageBlockDevice {
    fn open(path: &Path) -> io::Result<Self> {
        let mut options = OpenOptions::new();
        options.read(true).write(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            options.share_mode(0);
        }

        let file = options.open(path)?;
        let length = file.metadata()?.len();
        if length == 0 || !length.is_multiple_of(SECTOR_SIZE as u64) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "disk image size must be a nonzero multiple of 512 bytes",
            ));
        }

        Ok(Self {
            file,
            sectors: length / SECTOR_SIZE as u64,
        })
    }

    fn seek_sector(&mut self, sector: u64) -> io::Result<()> {
        if sector >= self.sectors {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "sector is outside the disk image",
            ));
        }
        let offset = sector
            .checked_mul(SECTOR_SIZE as u64)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "sector offset overflow"))?;
        self.file.seek(SeekFrom::Start(offset))?;
        Ok(())
    }
}

impl BlockDevice for ImageBlockDevice {
    type Error = io::Error;

    fn sector_count(&self) -> u64 {
        self.sectors
    }

    fn read_sector(
        &mut self,
        sector: u64,
        output: &mut [u8; SECTOR_SIZE],
    ) -> Result<(), Self::Error> {
        self.seek_sector(sector)?;
        self.file.read_exact(output)
    }

    fn write_sector(&mut self, sector: u64, input: &[u8; SECTOR_SIZE]) -> Result<(), Self::Error> {
        self.seek_sector(sector)?;
        self.file.write_all(input)
    }

    fn flush(&mut self) -> Result<(), Self::Error> {
        self.file.sync_all()
    }
}

fn main() {
    if let Err(error) = run() {
        eprintln!("IWAD import failed: {error}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), String> {
    let mut arguments = env::args_os().skip(1);
    let disk_path = arguments.next().ok_or_else(usage)?;
    let wad_path = arguments.next().ok_or_else(usage)?;
    let destination_name = arguments.next();
    if arguments.next().is_some() {
        return Err(usage());
    }

    let wad_path = Path::new(&wad_path);
    let metadata = fs::metadata(wad_path)
        .map_err(|error| format!("could not inspect {}: {error}", wad_path.display()))?;
    if metadata.len() > u64::from(u32::MAX) {
        return Err("IWAD exceeds the FAT16 file-size limit".to_owned());
    }
    if metadata.len() == 0 {
        return Err("IWAD file is empty".to_owned());
    }
    let wad = fs::read(wad_path)
        .map_err(|error| format!("could not read {}: {error}", wad_path.display()))?;
    validate_iwad(&wad)?;

    let destination_name = match destination_name {
        Some(name) => name,
        None => wad_path
            .file_name()
            .ok_or_else(|| "IWAD path has no file name".to_owned())?
            .to_os_string(),
    };
    let destination_name = destination_name
        .to_str()
        .ok_or_else(|| "destination name must be ASCII 8.3 text".to_owned())?;
    if destination_name.is_empty()
        || destination_name.contains('/')
        || destination_name.contains('\\')
    {
        return Err("destination must be a root-level 8.3 file name".to_owned());
    }

    let disk_path = Path::new(&disk_path);
    let mut device = ImageBlockDevice::open(disk_path).map_err(|error| {
        format!(
            "could not exclusively open {}: {error}",
            disk_path.display()
        )
    })?;
    let mut filesystem = match Fat16::mount(&mut device) {
        Ok(filesystem) => filesystem,
        Err(fat16::Error::Unformatted) => {
            return Err(
                "disk is unformatted; boot the OS, run `format yes`, shut QEMU down, and retry"
                    .to_owned(),
            );
        }
        Err(error) => return Err(format!("disk is not a supported FAT16 volume: {error:?}")),
    };
    filesystem
        .write_file(&mut device, destination_name, &wad)
        .map_err(|error| format!("could not write {destination_name} to FAT16: {error:?}"))?;
    device
        .flush()
        .map_err(|error| format!("could not flush disk image: {error}"))?;

    println!(
        "Imported {} bytes from {} as {} into {}",
        wad.len(),
        wad_path.display(),
        destination_name,
        disk_path.display()
    );
    Ok(())
}

fn validate_iwad(data: &[u8]) -> Result<(), String> {
    if data.len() < 12 || &data[..4] != b"IWAD" {
        return Err("file is not an IWAD (expected an IWAD header)".to_owned());
    }

    let lump_count = u32::from_le_bytes(data[4..8].try_into().expect("header length checked"));
    let directory_offset =
        u32::from_le_bytes(data[8..12].try_into().expect("header length checked"));
    if lump_count == 0 {
        return Err("IWAD directory is empty".to_owned());
    }
    let directory_length = lump_count
        .checked_mul(16)
        .ok_or_else(|| "IWAD directory length overflows".to_owned())?;
    let directory_end = directory_offset
        .checked_add(directory_length)
        .ok_or_else(|| "IWAD directory range overflows".to_owned())?;
    if directory_offset < 12 || directory_end as usize > data.len() {
        return Err("IWAD directory is outside the file".to_owned());
    }

    for entry in data[directory_offset as usize..directory_end as usize].chunks_exact(16) {
        let offset = u32::from_le_bytes(entry[0..4].try_into().expect("entry length checked"));
        let length = u32::from_le_bytes(entry[4..8].try_into().expect("entry length checked"));
        let end = offset
            .checked_add(length)
            .ok_or_else(|| "IWAD lump range overflows".to_owned())?;
        if end as usize > data.len() {
            return Err("IWAD lump is outside the file".to_owned());
        }
    }

    Ok(())
}

fn usage() -> String {
    "usage: import-doom-iwad <disk-image> <iwad-file> [destination-name]".to_owned()
}

#[cfg(test)]
mod tests {
    use std::fs::{self, OpenOptions};
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    use super::{ImageBlockDevice, validate_iwad};
    use os_kernel::fat16::Fat16;

    static NEXT_TEST_IMAGE: AtomicU64 = AtomicU64::new(0);

    fn create_test_image() -> (PathBuf, ImageBlockDevice) {
        let unique = NEXT_TEST_IMAGE.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "os-doom-iwad-import-{}-{unique}.img",
            std::process::id()
        ));
        let file = OpenOptions::new()
            .create_new(true)
            .read(true)
            .write(true)
            .open(&path)
            .unwrap();
        file.set_len(8 * 1024 * 1024).unwrap();
        let mut device = ImageBlockDevice {
            file,
            sectors: 8 * 1024 * 1024 / 512,
        };
        Fat16::format(&mut device).unwrap();
        (path, device)
    }

    fn synthetic_iwad() -> [u8; 32] {
        let mut wad = [0; 32];
        wad[..4].copy_from_slice(b"IWAD");
        wad[4..8].copy_from_slice(&1_u32.to_le_bytes());
        wad[8..12].copy_from_slice(&16_u32.to_le_bytes());
        wad[12..16].copy_from_slice(b"DEMO");
        wad[16..20].copy_from_slice(&12_u32.to_le_bytes());
        wad[20..24].copy_from_slice(&4_u32.to_le_bytes());
        wad[24..28].copy_from_slice(b"TEST");
        wad
    }

    #[test]
    fn validates_iwad_header_directory_and_lump_ranges() {
        let wad = synthetic_iwad();
        assert!(validate_iwad(&wad).is_ok());

        let mut bad_directory = wad;
        bad_directory[8..12].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(validate_iwad(&bad_directory).is_err());

        let mut bad_lump = wad;
        bad_lump[16..20].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(validate_iwad(&bad_lump).is_err());
    }

    #[test]
    fn imports_iwad_to_fat16_root_and_reads_it_back() {
        let (path, mut device) = create_test_image();
        let wad = synthetic_iwad();

        let mut filesystem = Fat16::mount(&mut device).unwrap();
        validate_iwad(&wad).unwrap();
        filesystem
            .write_file(&mut device, "DOOM1.WAD", &wad)
            .unwrap();

        let filesystem = Fat16::mount(&mut device).unwrap();
        let mut stored = [0; 32];
        assert_eq!(
            filesystem
                .read_file(&mut device, "DOOM1.WAD", &mut stored)
                .unwrap(),
            wad.len()
        );
        assert_eq!(stored, wad);

        drop(device);
        fs::remove_file(path).unwrap();
    }
}
