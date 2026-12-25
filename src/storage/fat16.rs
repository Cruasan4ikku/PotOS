use alloc::vec::Vec;

const SECTOR_SIZE: usize = 512;
const RESERVED_SECTORS: u32 = 1;
const FAT_COUNT: u8 = 2;
const ROOT_ENTRY_COUNT: u16 = 512;
const FAT16_MIN_CLUSTERS: u32 = 4085;
const FAT16_MAX_CLUSTERS: u32 = 65_524;
const FAT16_END_OF_CHAIN: u16 = 0xFFFF;
const FAT16_RESERVED_START: u16 = 0xFFF0;
pub const MAX_PATH_LENGTH: usize = 64;

pub trait BlockDevice {
    type Error;

    fn sector_count(&self) -> u64;
    fn read_sector(
        &mut self,
        sector: u64,
        output: &mut [u8; SECTOR_SIZE],
    ) -> Result<(), Self::Error>;
    fn write_sector(&mut self, sector: u64, input: &[u8; SECTOR_SIZE]) -> Result<(), Self::Error>;
    fn flush(&mut self) -> Result<(), Self::Error>;
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error<E> {
    Device(E),
    Unformatted,
    InvalidBootSector,
    InvalidGeometry,
    UnsupportedVolume,
    InvalidName,
    NotFound,
    NotRegularFile,
    NotDirectory,
    AlreadyExists,
    NoSpace,
    DirectoryFull,
    FileTooLarge,
    BufferTooSmall,
    OutOfMemory,
    CorruptFat,
    CommitStateUnknown,
    RollbackFailed,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DirectoryEntry {
    pub name: [u8; 11],
    pub size: u32,
    pub is_directory: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FileInfo {
    pub name: [u8; 11],
    pub size: u32,
    pub first_cluster: u16,
    pub directory_sector: u32,
    pub directory_offset: usize,
}

impl FileInfo {
    pub const EMPTY: Self = Self {
        name: [0; 11],
        size: 0,
        first_cluster: 0,
        directory_sector: 0,
        directory_offset: 0,
    };
}

#[derive(Clone, Copy)]
struct RootSlot {
    sector: u32,
    offset: usize,
    first_cluster: u16,
    is_directory: bool,
}

#[derive(Clone, Copy, Default)]
struct RootSlots {
    existing: Option<RootSlot>,
    free: Option<RootSlot>,
    last_cluster: Option<u16>,
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Directory {
    Root,
    Cluster(u16),
}

pub struct Fat16 {
    total_sectors: u32,
    sectors_per_cluster: u8,
    fat_count: u8,
    fat_size_sectors: u16,
    root_dir_start: u32,
    root_dir_sectors: u32,
    data_start: u32,
    cluster_count: u32,
    next_free_cluster: u32,
    reclaimed_clusters: u32,
}

#[path = "fat16/allocation.rs"]
mod allocation;
#[path = "fat16/directories.rs"]
mod directories;
#[path = "fat16/files.rs"]
mod files;
#[path = "fat16/mount.rs"]
mod mount;

fn format_geometry<E>(
    total_sectors: u32,
    sectors_per_cluster: u8,
    root_dir_sectors: u32,
) -> Result<(u16, u32), Error<E>> {
    let mut fat_size = 1u32;
    for _ in 0..16 {
        let data_start = RESERVED_SECTORS
            .checked_add(u32::from(FAT_COUNT) * fat_size)
            .and_then(|start| start.checked_add(root_dir_sectors))
            .ok_or(Error::InvalidGeometry)?;
        if data_start >= total_sectors {
            return Err(Error::UnsupportedVolume);
        }
        let clusters = (total_sectors - data_start) / u32::from(sectors_per_cluster);
        let required_entries = clusters.checked_add(2).ok_or(Error::InvalidGeometry)?;
        let required_bytes = required_entries
            .checked_mul(2)
            .ok_or(Error::InvalidGeometry)?;
        let required_fat_size = required_bytes.div_ceil(SECTOR_SIZE as u32);
        if required_fat_size <= fat_size {
            if !(FAT16_MIN_CLUSTERS..=FAT16_MAX_CLUSTERS).contains(&clusters) {
                return Err(Error::UnsupportedVolume);
            }
            let data_start = RESERVED_SECTORS + u32::from(FAT_COUNT) * fat_size + root_dir_sectors;
            return Ok((
                u16::try_from(fat_size).map_err(|_| Error::UnsupportedVolume)?,
                data_start,
            ));
        }
        fat_size = required_fat_size;
    }
    Err(Error::InvalidGeometry)
}

fn short_name<E>(name: &str) -> Result<[u8; 11], Error<E>> {
    let mut components = name.split('.');
    let base = components.next().ok_or(Error::InvalidName)?;
    let extension = components.next().unwrap_or("");
    if components.next().is_some() || base.is_empty() || base.len() > 8 || extension.len() > 3 {
        return Err(Error::InvalidName);
    }

    let mut result = [b' '; 11];
    for (index, byte) in base.bytes().enumerate() {
        let byte = byte.to_ascii_uppercase();
        if !valid_short_name_byte(byte) {
            return Err(Error::InvalidName);
        }
        result[index] = byte;
    }
    for (index, byte) in extension.bytes().enumerate() {
        let byte = byte.to_ascii_uppercase();
        if !valid_short_name_byte(byte) {
            return Err(Error::InvalidName);
        }
        result[8 + index] = byte;
    }
    Ok(result)
}

fn valid_short_name_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-')
}

fn is_regular_file_entry(entry: &[u8]) -> bool {
    entry[0] != 0 && entry[0] != 0xE5 && entry[11] & 0x18 == 0 && entry[11] & 0x0F != 0x0F
}

fn is_directory_entry(entry: &[u8]) -> bool {
    entry[0] != 0 && entry[0] != 0xE5 && entry[11] & 0x10 != 0 && entry[11] & 0x08 == 0
}

fn bitmap_contains(bitmap: &[u8], index: u32) -> bool {
    bitmap[index as usize / 8] & (1 << (index % 8)) != 0
}

fn bitmap_mark(bitmap: &mut [u8], index: u32) {
    bitmap[index as usize / 8] |= 1 << (index % 8);
}

fn write_directory_entry(
    entry: &mut [u8],
    name: &[u8; 11],
    attributes: u8,
    first_cluster: u16,
    size: u32,
) {
    entry.fill(0);
    entry[..11].copy_from_slice(name);
    entry[11] = attributes;
    put_u16(entry, 24, 0x0021);
    put_u16(entry, 26, first_cluster);
    put_u32(entry, 28, size);
}

fn get_u16(bytes: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes([bytes[offset], bytes[offset + 1]])
}

fn get_u32(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes([
        bytes[offset],
        bytes[offset + 1],
        bytes[offset + 2],
        bytes[offset + 3],
    ])
}

fn put_u16(bytes: &mut [u8], offset: usize, value: u16) {
    bytes[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
}

fn put_u32(bytes: &mut [u8], offset: usize, value: u32) {
    bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}

#[cfg(test)]
#[path = "fat16/tests.rs"]
mod tests;
