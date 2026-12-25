use alloc::collections::BTreeMap;
use alloc::format;
use alloc::vec;
use alloc::vec::Vec;

use super::{
    BlockDevice, DirectoryEntry, Error, FAT16_END_OF_CHAIN, FAT16_RESERVED_START, Fat16,
    SECTOR_SIZE,
};

#[derive(Clone)]
struct MemoryDisk {
    sectors: Vec<[u8; SECTOR_SIZE]>,
    read_count: usize,
    write_count: usize,
    fail_after_write: Option<usize>,
    injected_failure: bool,
}

impl MemoryDisk {
    fn new(sector_count: usize) -> Self {
        Self {
            sectors: vec![[0; SECTOR_SIZE]; sector_count],
            read_count: 0,
            write_count: 0,
            fail_after_write: None,
            injected_failure: false,
        }
    }
}

impl BlockDevice for MemoryDisk {
    type Error = ();

    fn sector_count(&self) -> u64 {
        self.sectors.len() as u64
    }

    fn read_sector(
        &mut self,
        sector: u64,
        output: &mut [u8; SECTOR_SIZE],
    ) -> Result<(), Self::Error> {
        let source = self.sectors.get(sector as usize).ok_or(())?;
        output.copy_from_slice(source);
        self.read_count += 1;
        Ok(())
    }

    fn write_sector(&mut self, sector: u64, input: &[u8; SECTOR_SIZE]) -> Result<(), Self::Error> {
        let destination = self.sectors.get_mut(sector as usize).ok_or(())?;
        destination.copy_from_slice(input);
        self.write_count += 1;
        if self.fail_after_write == Some(self.write_count) {
            self.fail_after_write = None;
            self.injected_failure = true;
            return Err(());
        }
        Ok(())
    }

    fn flush(&mut self) -> Result<(), Self::Error> {
        Ok(())
    }
}

struct SparseDisk {
    sector_count: u64,
    sectors: BTreeMap<u64, [u8; SECTOR_SIZE]>,
    write_count: usize,
}

impl SparseDisk {
    fn new(sector_count: u64) -> Self {
        Self {
            sector_count,
            sectors: BTreeMap::new(),
            write_count: 0,
        }
    }
}

impl BlockDevice for SparseDisk {
    type Error = ();

    fn sector_count(&self) -> u64 {
        self.sector_count
    }

    fn read_sector(
        &mut self,
        sector: u64,
        output: &mut [u8; SECTOR_SIZE],
    ) -> Result<(), Self::Error> {
        if sector >= self.sector_count {
            return Err(());
        }
        if let Some(contents) = self.sectors.get(&sector) {
            output.copy_from_slice(contents);
        } else {
            output.fill(0);
        }
        Ok(())
    }

    fn write_sector(&mut self, sector: u64, input: &[u8; SECTOR_SIZE]) -> Result<(), Self::Error> {
        if sector >= self.sector_count {
            return Err(());
        }
        self.sectors.insert(sector, *input);
        self.write_count += 1;
        Ok(())
    }

    fn flush(&mut self) -> Result<(), Self::Error> {
        Ok(())
    }
}

#[test]
fn formats_and_recovers_large_fat16_volumes() {
    let large_sector_count = 128u64 * 1024 * 1024 / SECTOR_SIZE as u64;
    let mut disk = SparseDisk::new(large_sector_count);
    Fat16::format(&mut disk).unwrap();
    let mut filesystem = Fat16::mount(&mut disk).unwrap();
    assert_eq!(filesystem.sectors_per_cluster, 4);
    assert!(filesystem.cluster_count > 60_000);

    filesystem
        .write_file(&mut disk, "LARGE.TXT", b"large volume")
        .unwrap();
    let highest_cluster = u16::try_from(filesystem.cluster_count + 1).unwrap();
    filesystem
        .set_fat_entry(&mut disk, highest_cluster, FAT16_END_OF_CHAIN)
        .unwrap();
    drop(filesystem);

    let filesystem = Fat16::mount(&mut disk).unwrap();
    assert_eq!(filesystem.reclaimed_clusters(), 1);
    assert_eq!(
        filesystem
            .read_fat_entry(&mut disk, highest_cluster)
            .unwrap(),
        0
    );
    let mut output = [0; 32];
    let length = filesystem
        .read_file(&mut disk, "LARGE.TXT", &mut output)
        .unwrap();
    assert_eq!(&output[..length], b"large volume");

    let too_large_sector_count = 132u64 * 1024 * 1024 / SECTOR_SIZE as u64;
    let mut too_large_disk = SparseDisk::new(too_large_sector_count);
    assert!(matches!(
        Fat16::format(&mut too_large_disk),
        Err(Error::UnsupportedVolume)
    ));
    assert_eq!(too_large_disk.write_count, 0);
}

#[test]
fn formats_mounts_lists_reads_and_replaces_files() {
    let mut disk = MemoryDisk::new(12_288);
    assert!(matches!(Fat16::mount(&mut disk), Err(Error::Unformatted)));
    Fat16::format(&mut disk).unwrap();
    let mut filesystem = Fat16::mount(&mut disk).unwrap();

    filesystem
        .write_file(&mut disk, "hello.txt", b"first contents")
        .unwrap();
    let mut output = [0; 64];
    let length = filesystem
        .read_file(&mut disk, "HELLO.TXT", &mut output)
        .unwrap();
    assert_eq!(&output[..length], b"first contents");

    filesystem
        .write_file(&mut disk, "hello.txt", b"replacement")
        .unwrap();
    let filesystem = Fat16::mount(&mut disk).unwrap();
    let length = filesystem
        .read_file(&mut disk, "hello.txt", &mut output)
        .unwrap();
    assert_eq!(&output[..length], b"replacement");

    let mut entries = Vec::<DirectoryEntry>::new();
    filesystem
        .list_files(&mut disk, "", |entry| entries.push(entry))
        .unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(&entries[0].name, b"HELLO   TXT");
    assert_eq!(entries[0].size, b"replacement".len() as u32);
    assert!(!entries[0].is_directory);
}

#[test]
fn renames_and_deletes_regular_files_without_touching_other_entries() {
    let mut disk = MemoryDisk::new(12_288);
    Fat16::format(&mut disk).unwrap();
    let mut filesystem = Fat16::mount(&mut disk).unwrap();
    filesystem.create_directory(&mut disk, "APPS").unwrap();
    filesystem
        .write_file(&mut disk, "APPS/OLD.TXT", b"keep these bytes")
        .unwrap();
    filesystem
        .write_file(&mut disk, "APPS/TAKEN.TXT", b"do not replace")
        .unwrap();

    filesystem
        .rename_file(&mut disk, "APPS/OLD.TXT", "APPS/NEW.TXT")
        .unwrap();
    assert!(matches!(
        filesystem.open_file(&mut disk, "APPS/OLD.TXT"),
        Err(Error::NotFound)
    ));
    assert!(matches!(
        filesystem.rename_file(&mut disk, "APPS/NEW.TXT", "APPS/TAKEN.TXT"),
        Err(Error::AlreadyExists)
    ));
    assert!(matches!(
        filesystem.rename_file(&mut disk, "APPS/NEW.TXT", "NEW.TXT"),
        Err(Error::InvalidName)
    ));

    let mut output = [0; 32];
    let length = filesystem
        .read_file(&mut disk, "APPS/NEW.TXT", &mut output)
        .unwrap();
    assert_eq!(&output[..length], b"keep these bytes");
    filesystem.delete_file(&mut disk, "APPS/NEW.TXT").unwrap();
    assert!(matches!(
        filesystem.open_file(&mut disk, "APPS/NEW.TXT"),
        Err(Error::NotFound)
    ));
    let mut entries = Vec::new();
    filesystem
        .list_files(&mut disk, "APPS", |entry| entries.push(entry))
        .unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(&entries[0].name, b"TAKEN   TXT");
    let length = filesystem
        .read_file(&mut disk, "APPS/TAKEN.TXT", &mut output)
        .unwrap();
    assert_eq!(&output[..length], b"do not replace");
}

#[test]
fn reports_allocated_cluster_usage_and_volume_capacity() {
    let mut disk = MemoryDisk::new(12_288);
    Fat16::format(&mut disk).unwrap();
    let mut filesystem = Fat16::mount(&mut disk).unwrap();
    assert_eq!(
        filesystem.space_usage(&mut disk).unwrap(),
        (0, 12_288 * SECTOR_SIZE as u64)
    );

    filesystem
        .write_file(&mut disk, "SMALL.TXT", b"one allocated cluster")
        .unwrap();
    assert_eq!(
        filesystem.space_usage(&mut disk).unwrap(),
        (SECTOR_SIZE as u64, 12_288 * SECTOR_SIZE as u64)
    );
}

#[test]
fn random_file_reads_cache_fat_sectors_while_walking_long_chains() {
    let mut disk = MemoryDisk::new(12_288);
    Fat16::format(&mut disk).unwrap();
    let mut filesystem = Fat16::mount(&mut disk).unwrap();
    let contents = vec![0xA5; 1024 * 1024];
    filesystem
        .write_file(&mut disk, "LARGE.WAD", &contents)
        .unwrap();
    let file = filesystem.open_file(&mut disk, "LARGE.WAD").unwrap();

    disk.read_count = 0;
    let mut output = [0; 1];
    assert_eq!(
        filesystem
            .read_at(&mut disk, &file, 768 * 1024, &mut output)
            .unwrap(),
        1
    );
    assert_eq!(output, [0xA5]);
    assert!(disk.read_count <= 16, "read {} sectors", disk.read_count);
}

#[test]
fn mount_reclaims_orphan_chains_and_preserves_live_files_and_bad_clusters() {
    let mut disk = MemoryDisk::new(12_288);
    Fat16::format(&mut disk).unwrap();
    let mut filesystem = Fat16::mount(&mut disk).unwrap();
    filesystem
        .write_file(&mut disk, "KEEP.TXT", b"live contents")
        .unwrap();
    let live_file = filesystem.open_file(&mut disk, "KEEP.TXT").unwrap();

    let first_orphan = filesystem.find_free_cluster(&mut disk).unwrap();
    filesystem
        .set_fat_entry(&mut disk, first_orphan, FAT16_END_OF_CHAIN)
        .unwrap();
    let second_orphan = filesystem.find_free_cluster(&mut disk).unwrap();
    filesystem
        .set_fat_entry(&mut disk, first_orphan, second_orphan)
        .unwrap();
    filesystem
        .set_fat_entry(&mut disk, second_orphan, FAT16_END_OF_CHAIN)
        .unwrap();
    let bad_cluster = filesystem.find_free_cluster(&mut disk).unwrap();
    filesystem
        .set_fat_entry(&mut disk, bad_cluster, 0xFFF7)
        .unwrap();
    drop(filesystem);

    let filesystem = Fat16::mount(&mut disk).unwrap();
    assert_eq!(filesystem.reclaimed_clusters(), 2);
    assert_eq!(
        filesystem.read_fat_entry(&mut disk, first_orphan).unwrap(),
        0
    );
    assert_eq!(
        filesystem.read_fat_entry(&mut disk, second_orphan).unwrap(),
        0
    );
    assert_eq!(
        filesystem.read_fat_entry(&mut disk, bad_cluster).unwrap(),
        0xFFF7
    );
    assert_ne!(
        filesystem
            .read_fat_entry(&mut disk, live_file.first_cluster)
            .unwrap(),
        0
    );

    let mut output = [0; 32];
    let length = filesystem
        .read_file(&mut disk, "KEEP.TXT", &mut output)
        .unwrap();
    assert_eq!(&output[..length], b"live contents");
}

#[test]
fn mount_does_not_reclaim_orphans_when_a_reachable_chain_is_corrupt() {
    let mut disk = MemoryDisk::new(12_288);
    Fat16::format(&mut disk).unwrap();
    let mut filesystem = Fat16::mount(&mut disk).unwrap();
    filesystem
        .write_file(&mut disk, "BROKEN.TXT", b"live contents")
        .unwrap();
    let file = filesystem.open_file(&mut disk, "BROKEN.TXT").unwrap();
    let orphan = filesystem.find_free_cluster(&mut disk).unwrap();
    filesystem
        .set_fat_entry(&mut disk, orphan, FAT16_END_OF_CHAIN)
        .unwrap();
    filesystem
        .set_fat_entry(&mut disk, file.first_cluster, FAT16_RESERVED_START)
        .unwrap();
    disk.write_count = 0;

    assert!(matches!(Fat16::mount(&mut disk), Err(Error::CorruptFat)));
    assert_eq!(disk.write_count, 0);
    assert_eq!(
        filesystem.read_fat_entry(&mut disk, orphan).unwrap(),
        FAT16_END_OF_CHAIN
    );
}

#[test]
fn replacement_survives_write_errors_after_sector_updates() {
    let mut original_disk = MemoryDisk::new(12_288);
    Fat16::format(&mut original_disk).unwrap();
    let mut filesystem = Fat16::mount(&mut original_disk).unwrap();
    filesystem
        .write_file(&mut original_disk, "SAFE.TXT", b"old contents")
        .unwrap();
    drop(filesystem);

    let replacement = [0xA5; 800];
    for fail_after_write in 1..=11 {
        let mut disk = original_disk.clone();
        disk.write_count = 0;
        disk.fail_after_write = Some(fail_after_write);
        disk.injected_failure = false;

        let mut filesystem = Fat16::mount(&mut disk).unwrap();
        let _ = filesystem.write_file(&mut disk, "SAFE.TXT", &replacement);
        assert!(disk.injected_failure);
        disk.fail_after_write = None;
        drop(filesystem);

        let filesystem = Fat16::mount(&mut disk).unwrap();
        let mut output = [0; 800];
        let length = filesystem
            .read_file(&mut disk, "SAFE.TXT", &mut output)
            .unwrap();
        assert!(
            (&output[..length] == b"old contents") || (&output[..length] == replacement.as_slice())
        );
    }
}

#[test]
fn creates_lists_and_accesses_nested_directories() {
    let mut disk = MemoryDisk::new(12_288);
    Fat16::format(&mut disk).unwrap();
    let mut filesystem = Fat16::mount(&mut disk).unwrap();

    filesystem.create_directory(&mut disk, "apps").unwrap();
    filesystem.create_directory(&mut disk, "APPS/DATA").unwrap();
    filesystem
        .write_file(&mut disk, "APPS/DATA/INFO.TXT", b"nested contents")
        .unwrap();

    let mut output = [0; 32];
    let length = filesystem
        .read_file(&mut disk, "/APPS/DATA/INFO.TXT", &mut output)
        .unwrap();
    assert_eq!(&output[..length], b"nested contents");
    assert_eq!(
        filesystem.create_directory(&mut disk, "APPS/DATA"),
        Err(Error::AlreadyExists)
    );
    assert_eq!(
        filesystem.read_file(&mut disk, "APPS/DATA", &mut output),
        Err(Error::NotRegularFile)
    );
    assert_eq!(
        filesystem.create_directory(&mut disk, "APPS/DATA/CHILD/FAIL"),
        Err(Error::NotFound)
    );
    assert_eq!(
        filesystem.write_file(&mut disk, "APPS/DATA/INFO.TXT/FAIL.TXT", b"x"),
        Err(Error::NotDirectory)
    );

    let mut root_entries = Vec::<DirectoryEntry>::new();
    filesystem
        .list_files(&mut disk, "", |entry| root_entries.push(entry))
        .unwrap();
    assert_eq!(root_entries.len(), 1);
    assert!(root_entries[0].is_directory);
    assert_eq!(&root_entries[0].name, b"APPS       ");

    let mut nested_entries = Vec::<DirectoryEntry>::new();
    filesystem
        .list_files(&mut disk, "APPS/DATA", |entry| nested_entries.push(entry))
        .unwrap();
    assert_eq!(nested_entries.len(), 1);
    assert!(!nested_entries[0].is_directory);
    assert_eq!(&nested_entries[0].name, b"INFO    TXT");

    let filesystem = Fat16::mount(&mut disk).unwrap();
    let length = filesystem
        .read_file(&mut disk, "APPS/DATA/INFO.TXT", &mut output)
        .unwrap();
    assert_eq!(&output[..length], b"nested contents");
}

#[test]
fn grows_nested_directories_when_their_cluster_is_full() {
    let mut disk = MemoryDisk::new(12_288);
    Fat16::format(&mut disk).unwrap();
    let mut filesystem = Fat16::mount(&mut disk).unwrap();
    filesystem.create_directory(&mut disk, "APPS").unwrap();

    for index in 0..14 {
        filesystem
            .write_file(&mut disk, &format!("APPS/F{index:02}.TXT"), &[])
            .unwrap();
    }
    filesystem
        .create_directory(&mut disk, "APPS/SUBDIR")
        .unwrap();

    filesystem
        .create_directory(&mut disk, "APPS/WRITES")
        .unwrap();
    for index in 0..15 {
        filesystem
            .write_file(&mut disk, &format!("APPS/WRITES/F{index:02}.TXT"), b"x")
            .unwrap();
    }

    let mut app_entries = Vec::<DirectoryEntry>::new();
    filesystem
        .list_files(&mut disk, "APPS", |entry| app_entries.push(entry))
        .unwrap();
    assert_eq!(app_entries.len(), 16);
    assert!(
        app_entries
            .iter()
            .any(|entry| { entry.name == *b"SUBDIR     " && entry.is_directory })
    );

    let mut nested_entries = Vec::<DirectoryEntry>::new();
    filesystem
        .list_files(&mut disk, "APPS/WRITES", |entry| nested_entries.push(entry))
        .unwrap();
    assert_eq!(nested_entries.len(), 15);

    let filesystem = Fat16::mount(&mut disk).unwrap();
    let mut output = [0; 1];
    let length = filesystem
        .read_file(&mut disk, "APPS/WRITES/F14.TXT", &mut output)
        .unwrap();
    assert_eq!(&output[..length], b"x");
}

#[test]
fn streams_file_data_across_clusters_and_remounts() {
    let mut disk = MemoryDisk::new(12_288);
    Fat16::format(&mut disk).unwrap();
    let mut filesystem = Fat16::mount(&mut disk).unwrap();
    filesystem.write_file(&mut disk, "stream.bin", &[]).unwrap();
    let mut file = filesystem.open_file(&mut disk, "STREAM.BIN").unwrap();

    let mut expected = [0; 1025];
    for (index, byte) in expected.iter_mut().enumerate() {
        *byte = (index as u8).wrapping_mul(19).wrapping_add(7);
    }
    let mut written = 0;
    while written < expected.len() {
        let count = filesystem
            .append_file(&mut disk, &mut file, &expected[written..])
            .unwrap();
        assert_ne!(count, 0);
        written += count;
    }
    assert_eq!(file.size, expected.len() as u32);

    let mut actual = [0; 700];
    let count = filesystem
        .read_at(&mut disk, &file, 450, &mut actual)
        .unwrap();
    assert_eq!(count, expected.len() - 450);
    assert_eq!(&actual[..count], &expected[450..]);
    assert_eq!(
        filesystem.read_at(&mut disk, &file, file.size, &mut actual),
        Ok(0)
    );

    let filesystem = Fat16::mount(&mut disk).unwrap();
    let file = filesystem.open_file(&mut disk, "STREAM.BIN").unwrap();
    let mut recovered = [0; 1025];
    let count = filesystem
        .read_at(&mut disk, &file, 0, &mut recovered)
        .unwrap();
    assert_eq!(count, expected.len());
    assert_eq!(recovered, expected);
}

#[test]
fn append_recovers_a_linked_cluster_before_size_commit() {
    let mut disk = MemoryDisk::new(12_288);
    Fat16::format(&mut disk).unwrap();
    let mut filesystem = Fat16::mount(&mut disk).unwrap();
    filesystem
        .write_file(&mut disk, "RECOVER.BIN", &[])
        .unwrap();
    let mut file = filesystem.open_file(&mut disk, "RECOVER.BIN").unwrap();

    let first = [0x31; SECTOR_SIZE];
    assert_eq!(
        filesystem.append_file(&mut disk, &mut file, &first),
        Ok(SECTOR_SIZE)
    );
    let orphan_tail = filesystem.find_free_cluster(&mut disk).unwrap();
    filesystem
        .set_fat_entry(&mut disk, orphan_tail, FAT16_END_OF_CHAIN)
        .unwrap();
    let second_sector = [0x52; SECTOR_SIZE];
    let lba = filesystem.cluster_lba::<()>(orphan_tail).unwrap();
    disk.write_sector(u64::from(lba), &second_sector).unwrap();
    disk.flush().unwrap();
    filesystem
        .set_fat_entry(&mut disk, file.first_cluster, orphan_tail)
        .unwrap();

    let mut filesystem = Fat16::mount(&mut disk).unwrap();
    let mut file = filesystem.open_file(&mut disk, "RECOVER.BIN").unwrap();
    let second = [0x73; SECTOR_SIZE];
    assert_eq!(
        filesystem.append_file(&mut disk, &mut file, &second),
        Ok(SECTOR_SIZE)
    );
    assert_eq!(file.size, (SECTOR_SIZE * 2) as u32);
    let mut recovered = [0; SECTOR_SIZE * 2];
    assert_eq!(
        filesystem.read_at(&mut disk, &file, 0, &mut recovered),
        Ok(recovered.len())
    );
    assert_eq!(&recovered[..SECTOR_SIZE], &first);
    assert_eq!(&recovered[SECTOR_SIZE..], &second);
}

#[test]
fn append_reports_sector_error_and_refreshes_committed_file_state() {
    let mut disk = MemoryDisk::new(12_288);
    Fat16::format(&mut disk).unwrap();
    let mut filesystem = Fat16::mount(&mut disk).unwrap();
    filesystem
        .write_file(&mut disk, "APPEND.TXT", b"old")
        .unwrap();
    let mut file = filesystem.open_file(&mut disk, "APPEND.TXT").unwrap();

    disk.write_count = 0;
    disk.fail_after_write = Some(2);
    assert_eq!(
        filesystem.append_file(&mut disk, &mut file, b"new"),
        Err(Error::Device(()))
    );
    assert_eq!(file.size, 6);
    disk.fail_after_write = None;

    let mut output = [0; 8];
    let length = filesystem
        .read_file(&mut disk, "APPEND.TXT", &mut output)
        .unwrap();
    assert_eq!(&output[..length], b"oldnew");
}

#[test]
fn rejects_invalid_names_and_short_volumes() {
    let mut disk = MemoryDisk::new(12_288);
    Fat16::format(&mut disk).unwrap();
    let mut filesystem = Fat16::mount(&mut disk).unwrap();
    assert_eq!(
        filesystem.write_file(&mut disk, "two.parts.txt", b"x"),
        Err(Error::InvalidName)
    );
    assert_eq!(
        filesystem.read_file(&mut disk, "missing.txt", &mut [0; 8]),
        Err(Error::NotFound)
    );

    let mut small_disk = MemoryDisk::new(1024);
    assert_eq!(
        Fat16::format(&mut small_disk),
        Err(Error::UnsupportedVolume)
    );
}
