use super::*;

impl Fat16 {
    pub fn list_files<D: BlockDevice>(
        &self,
        device: &mut D,
        path: &str,
        mut visit: impl FnMut(DirectoryEntry),
    ) -> Result<(), Error<D::Error>> {
        let directory = self.resolve_directory(device, path)?;
        match directory {
            Directory::Root => {
                for sector_offset in 0..self.root_dir_sectors {
                    if self.list_directory_sector(
                        device,
                        self.root_dir_start + sector_offset,
                        &mut visit,
                    )? {
                        break;
                    }
                }
            }
            Directory::Cluster(first_cluster) => {
                let mut cluster = first_cluster;
                let mut ended = false;
                for _ in 0..self.cluster_count {
                    let cluster_lba = self.cluster_lba(cluster)?;
                    let mut at_end = false;
                    for sector_offset in 0..u32::from(self.sectors_per_cluster) {
                        if self.list_directory_sector(
                            device,
                            cluster_lba + sector_offset,
                            &mut visit,
                        )? {
                            at_end = true;
                            break;
                        }
                    }
                    if at_end {
                        ended = true;
                        break;
                    }
                    let next = self.read_fat_entry(device, cluster)?;
                    if next >= 0xFFF8 {
                        ended = true;
                        break;
                    }
                    if next < 2 || next >= FAT16_RESERVED_START {
                        return Err(Error::CorruptFat);
                    }
                    self.validate_cluster(next)?;
                    cluster = next;
                }
                if !ended {
                    return Err(Error::CorruptFat);
                }
            }
        }
        Ok(())
    }

    pub fn open_file<D: BlockDevice>(
        &self,
        device: &mut D,
        path: &str,
    ) -> Result<FileInfo, Error<D::Error>> {
        let (directory, short_name) = self.resolve_parent(device, path)?;
        let slot = self
            .find_directory_slots(device, directory, &short_name)?
            .existing
            .ok_or(Error::NotFound)?;
        if slot.is_directory {
            return Err(Error::NotRegularFile);
        }
        let mut sector = [0; SECTOR_SIZE];
        device
            .read_sector(u64::from(slot.sector), &mut sector)
            .map_err(Error::Device)?;
        let entry = &sector[slot.offset..slot.offset + 32];
        if !is_regular_file_entry(entry) {
            return Err(Error::NotRegularFile);
        }
        let size = get_u32(entry, 28);
        let first_cluster = get_u16(entry, 26);
        let maximum_size = u64::from(self.cluster_count)
            * u64::from(self.sectors_per_cluster)
            * SECTOR_SIZE as u64;
        if u64::from(size) > maximum_size || (size != 0 && first_cluster == 0) {
            return Err(Error::CorruptFat);
        }
        if size != 0 {
            self.validate_cluster(first_cluster)?;
        }
        Ok(FileInfo {
            name: short_name,
            size,
            first_cluster,
            directory_sector: slot.sector,
            directory_offset: slot.offset,
        })
    }

    pub fn create_directory<D: BlockDevice>(
        &mut self,
        device: &mut D,
        path: &str,
    ) -> Result<(), Error<D::Error>> {
        let (parent, name) = self.resolve_parent(device, path)?;
        let slots = self.find_directory_slots_for_create(device, parent, &name)?;
        if slots.existing.is_some() {
            return Err(Error::AlreadyExists);
        }
        let slot = slots.free.ok_or(Error::DirectoryFull)?;
        let cluster = self.find_free_cluster(device)?;
        let mut parent_entry_attempted = false;
        let setup = (|| {
            self.set_fat_entry(device, cluster, FAT16_END_OF_CHAIN)?;
            let cluster_lba = self.cluster_lba(cluster)?;
            for sector_offset in 0..u32::from(self.sectors_per_cluster) {
                let mut sector = [0; SECTOR_SIZE];
                if sector_offset == 0 {
                    write_directory_entry(&mut sector[..32], b".          ", 0x10, cluster, 0);
                    write_directory_entry(
                        &mut sector[32..64],
                        b"..         ",
                        0x10,
                        match parent {
                            Directory::Root => 0,
                            Directory::Cluster(parent_cluster) => parent_cluster,
                        },
                        0,
                    );
                }
                device
                    .write_sector(u64::from(cluster_lba + sector_offset), &sector)
                    .map_err(Error::Device)?;
            }
            device.flush().map_err(Error::Device)?;

            let mut parent_sector = [0; SECTOR_SIZE];
            device
                .read_sector(u64::from(slot.sector), &mut parent_sector)
                .map_err(Error::Device)?;
            write_directory_entry(
                &mut parent_sector[slot.offset..slot.offset + 32],
                &name,
                0x10,
                cluster,
                0,
            );
            parent_entry_attempted = true;
            device
                .write_sector(u64::from(slot.sector), &parent_sector)
                .map_err(Error::Device)?;
            device.flush().map_err(Error::Device)
        })();
        if let Err(error) = setup {
            if parent_entry_attempted {
                return Err(error);
            }
            if self.set_fat_entry(device, cluster, 0).is_err() {
                return Err(Error::RollbackFailed);
            }
            return Err(error);
        }
        Ok(())
    }

    pub fn delete_file<D: BlockDevice>(
        &mut self,
        device: &mut D,
        path: &str,
    ) -> Result<(), Error<D::Error>> {
        let file = self.open_file(device, path)?;
        let mut sector = [0; SECTOR_SIZE];
        device
            .read_sector(u64::from(file.directory_sector), &mut sector)
            .map_err(Error::Device)?;
        let entry = &mut sector[file.directory_offset..file.directory_offset + 32];
        if entry[..11] != file.name || !is_regular_file_entry(entry) {
            return Err(Error::CorruptFat);
        }
        entry[0] = 0xE5;
        device
            .write_sector(u64::from(file.directory_sector), &sector)
            .map_err(|_| Error::CommitStateUnknown)?;
        device.flush().map_err(|_| Error::CommitStateUnknown)?;
        if file.first_cluster != 0 && self.free_chain(device, file.first_cluster).is_err() {
            return Err(Error::CommitStateUnknown);
        }
        Ok(())
    }

    pub fn rename_file<D: BlockDevice>(
        &mut self,
        device: &mut D,
        source: &str,
        destination: &str,
    ) -> Result<(), Error<D::Error>> {
        let file = self.open_file(device, source)?;
        let (source_directory, source_name) = self.resolve_parent(device, source)?;
        let (destination_directory, destination_name) = self.resolve_parent(device, destination)?;
        if source_directory != destination_directory {
            return Err(Error::InvalidName);
        }
        if source_name == destination_name {
            return Ok(());
        }
        if self
            .find_directory_slots(device, destination_directory, &destination_name)?
            .existing
            .is_some()
        {
            return Err(Error::AlreadyExists);
        }

        let mut sector = [0; SECTOR_SIZE];
        device
            .read_sector(u64::from(file.directory_sector), &mut sector)
            .map_err(Error::Device)?;
        let entry = &mut sector[file.directory_offset..file.directory_offset + 32];
        if entry[..11] != source_name || !is_regular_file_entry(entry) {
            return Err(Error::CorruptFat);
        }
        entry[..11].copy_from_slice(&destination_name);
        device
            .write_sector(u64::from(file.directory_sector), &sector)
            .map_err(|_| Error::CommitStateUnknown)?;
        device.flush().map_err(|_| Error::CommitStateUnknown)
    }

    fn resolve_directory<D: BlockDevice>(
        &self,
        device: &mut D,
        path: &str,
    ) -> Result<Directory, Error<D::Error>> {
        let path = path.strip_prefix('/').unwrap_or(path);
        if path.is_empty() {
            return Ok(Directory::Root);
        }
        if path.len() > MAX_PATH_LENGTH || path.ends_with('/') {
            return Err(Error::InvalidName);
        }
        let mut directory = Directory::Root;
        for component in path.split('/') {
            let component_name = short_name(component)?;
            let slot = self
                .find_directory_slots(device, directory, &component_name)?
                .existing
                .ok_or(Error::NotFound)?;
            if !slot.is_directory {
                return Err(Error::NotDirectory);
            }
            self.validate_cluster(slot.first_cluster)?;
            directory = Directory::Cluster(slot.first_cluster);
        }
        Ok(directory)
    }

    pub(super) fn resolve_parent<D: BlockDevice>(
        &self,
        device: &mut D,
        path: &str,
    ) -> Result<(Directory, [u8; 11]), Error<D::Error>> {
        let path = path.strip_prefix('/').unwrap_or(path);
        if path.is_empty() || path.len() > MAX_PATH_LENGTH {
            return Err(Error::InvalidName);
        }
        let (parent, leaf) = match path.rsplit_once('/') {
            Some((parent, leaf)) => (parent, leaf),
            None => ("", path),
        };
        if leaf.is_empty() {
            return Err(Error::InvalidName);
        }
        Ok((self.resolve_directory(device, parent)?, short_name(leaf)?))
    }

    fn find_directory_slots<D: BlockDevice>(
        &self,
        device: &mut D,
        directory: Directory,
        name: &[u8; 11],
    ) -> Result<RootSlots, Error<D::Error>> {
        let mut slots = RootSlots::default();
        match directory {
            Directory::Root => {
                for sector_offset in 0..self.root_dir_sectors {
                    if self.scan_directory_sector(
                        device,
                        self.root_dir_start + sector_offset,
                        name,
                        &mut slots,
                    )? {
                        break;
                    }
                }
            }
            Directory::Cluster(first_cluster) => {
                let mut cluster = first_cluster;
                let mut ended = false;
                for _ in 0..self.cluster_count {
                    slots.last_cluster = Some(cluster);
                    let cluster_lba = self.cluster_lba(cluster)?;
                    let mut at_end = false;
                    for sector_offset in 0..u32::from(self.sectors_per_cluster) {
                        if self.scan_directory_sector(
                            device,
                            cluster_lba + sector_offset,
                            name,
                            &mut slots,
                        )? {
                            at_end = true;
                            break;
                        }
                    }
                    if at_end {
                        ended = true;
                        break;
                    }
                    let next = self.read_fat_entry(device, cluster)?;
                    if next >= 0xFFF8 {
                        ended = true;
                        break;
                    }
                    if next < 2 || next >= FAT16_RESERVED_START {
                        return Err(Error::CorruptFat);
                    }
                    self.validate_cluster(next)?;
                    cluster = next;
                }
                if !ended {
                    return Err(Error::CorruptFat);
                }
            }
        }
        Ok(slots)
    }

    pub(super) fn find_directory_slots_for_create<D: BlockDevice>(
        &mut self,
        device: &mut D,
        directory: Directory,
        name: &[u8; 11],
    ) -> Result<RootSlots, Error<D::Error>> {
        let mut slots = self.find_directory_slots(device, directory, name)?;
        if slots.existing.is_some() || slots.free.is_some() {
            return Ok(slots);
        }
        let Directory::Cluster(_) = directory else {
            return Ok(slots);
        };
        let previous_cluster = slots.last_cluster.ok_or(Error::CorruptFat)?;
        let new_cluster = self.find_free_cluster(device)?;
        let setup = (|| {
            self.set_fat_entry(device, new_cluster, FAT16_END_OF_CHAIN)?;
            let first_sector = self.cluster_lba(new_cluster)?;
            for sector_offset in 0..u32::from(self.sectors_per_cluster) {
                device
                    .write_sector(u64::from(first_sector + sector_offset), &[0; SECTOR_SIZE])
                    .map_err(Error::Device)?;
            }
            device.flush().map_err(Error::Device)?;
            self.set_fat_entry(device, previous_cluster, new_cluster)
        })();
        if let Err(error) = setup {
            if self
                .set_fat_entry(device, previous_cluster, FAT16_END_OF_CHAIN)
                .is_err()
                || self.set_fat_entry(device, new_cluster, 0).is_err()
            {
                return Err(Error::RollbackFailed);
            }
            return Err(error);
        }
        slots.free = Some(RootSlot {
            sector: self.cluster_lba(new_cluster)?,
            offset: 0,
            first_cluster: 0,
            is_directory: false,
        });
        slots.last_cluster = Some(new_cluster);
        Ok(slots)
    }

    fn list_directory_sector<D: BlockDevice>(
        &self,
        device: &mut D,
        lba: u32,
        visit: &mut impl FnMut(DirectoryEntry),
    ) -> Result<bool, Error<D::Error>> {
        let mut sector = [0; SECTOR_SIZE];
        device
            .read_sector(u64::from(lba), &mut sector)
            .map_err(Error::Device)?;
        for entry in sector.chunks_exact(32) {
            if entry[0] == 0 {
                return Ok(true);
            }
            if entry[0] == 0xE5 || entry[11] & 0x08 != 0 || entry[11] & 0x0F == 0x0F {
                continue;
            }
            let mut name = [0; 11];
            name.copy_from_slice(&entry[..11]);
            if name == *b".          " || name == *b"..         " {
                continue;
            }
            let is_directory = is_directory_entry(entry);
            if !is_directory && !is_regular_file_entry(entry) {
                continue;
            }
            visit(DirectoryEntry {
                name,
                size: if is_directory { 0 } else { get_u32(entry, 28) },
                is_directory,
            });
        }
        Ok(false)
    }

    fn scan_directory_sector<D: BlockDevice>(
        &self,
        device: &mut D,
        sector_lba: u32,
        name: &[u8; 11],
        slots: &mut RootSlots,
    ) -> Result<bool, Error<D::Error>> {
        let mut sector = [0; SECTOR_SIZE];
        device
            .read_sector(u64::from(sector_lba), &mut sector)
            .map_err(Error::Device)?;
        for (entry_index, entry) in sector.chunks_exact(32).enumerate() {
            let offset = entry_index * 32;
            if entry[0] == 0 {
                if slots.free.is_none() {
                    slots.free = Some(RootSlot {
                        sector: sector_lba,
                        offset,
                        first_cluster: 0,
                        is_directory: false,
                    });
                }
                return Ok(true);
            }
            if entry[0] == 0xE5 {
                slots.free.get_or_insert(RootSlot {
                    sector: sector_lba,
                    offset,
                    first_cluster: 0,
                    is_directory: false,
                });
                continue;
            }
            if entry[11] & 0x08 != 0 || entry[11] & 0x0F == 0x0F || entry[..11] != *name {
                continue;
            }
            let is_directory = is_directory_entry(entry);
            if !is_directory && !is_regular_file_entry(entry) {
                continue;
            }
            slots.existing = Some(RootSlot {
                sector: sector_lba,
                offset,
                first_cluster: get_u16(entry, 26),
                is_directory,
            });
            return Ok(true);
        }
        Ok(false)
    }

    pub(super) fn update_directory_entry<D: BlockDevice>(
        &self,
        device: &mut D,
        file: &FileInfo,
        first_cluster: u16,
        size: u32,
    ) -> Result<(), Error<D::Error>> {
        let mut sector = [0; SECTOR_SIZE];
        device
            .read_sector(u64::from(file.directory_sector), &mut sector)
            .map_err(Error::Device)?;
        let entry = &mut sector[file.directory_offset..file.directory_offset + 32];
        if entry[..11] != file.name || !is_regular_file_entry(entry) {
            return Err(Error::CorruptFat);
        }
        put_u16(entry, 26, first_cluster);
        put_u32(entry, 28, size);
        device
            .write_sector(u64::from(file.directory_sector), &sector)
            .map_err(Error::Device)
    }

    pub(super) fn refresh_file_info<D: BlockDevice>(
        &self,
        device: &mut D,
        file: &mut FileInfo,
    ) -> Result<(), Error<D::Error>> {
        let mut sector = [0; SECTOR_SIZE];
        device
            .read_sector(u64::from(file.directory_sector), &mut sector)
            .map_err(Error::Device)?;
        let entry = &sector[file.directory_offset..file.directory_offset + 32];
        if entry[..11] != file.name || !is_regular_file_entry(entry) {
            return Err(Error::CorruptFat);
        }
        let size = get_u32(entry, 28);
        let first_cluster = get_u16(entry, 26);
        if size != 0 {
            self.validate_cluster(first_cluster)?;
        }
        file.size = size;
        file.first_cluster = first_cluster;
        Ok(())
    }
}
