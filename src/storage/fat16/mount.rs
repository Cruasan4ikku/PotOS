use super::*;

impl Fat16 {
    pub fn format<D: BlockDevice>(device: &mut D) -> Result<(), Error<D::Error>> {
        let total_sectors =
            u32::try_from(device.sector_count()).map_err(|_| Error::UnsupportedVolume)?;
        let sectors_per_cluster = if total_sectors >= 65_536 { 4 } else { 1 };
        let root_dir_sectors = (u32::from(ROOT_ENTRY_COUNT) * 32).div_ceil(SECTOR_SIZE as u32);
        let (fat_size_sectors, data_start) =
            format_geometry(total_sectors, sectors_per_cluster, root_dir_sectors)?;

        let mut sector = [0; SECTOR_SIZE];
        device.write_sector(0, &sector).map_err(Error::Device)?;
        for lba in RESERVED_SECTORS..data_start {
            device
                .write_sector(u64::from(lba), &sector)
                .map_err(Error::Device)?;
        }

        for fat_index in 0..FAT_COUNT {
            sector[0] = 0xF8;
            sector[1] = 0xFF;
            sector[2] = 0xFF;
            sector[3] = 0xFF;
            let lba = RESERVED_SECTORS + u32::from(fat_index) * u32::from(fat_size_sectors);
            device
                .write_sector(u64::from(lba), &sector)
                .map_err(Error::Device)?;
            sector.fill(0);
        }

        let mut boot_sector = [0; SECTOR_SIZE];
        boot_sector[0..3].copy_from_slice(&[0xEB, 0x3C, 0x90]);
        boot_sector[3..11].copy_from_slice(b"OSFAT16 ");
        put_u16(&mut boot_sector, 11, SECTOR_SIZE as u16);
        boot_sector[13] = sectors_per_cluster;
        put_u16(&mut boot_sector, 14, RESERVED_SECTORS as u16);
        boot_sector[16] = FAT_COUNT;
        put_u16(&mut boot_sector, 17, ROOT_ENTRY_COUNT);
        if total_sectors <= u32::from(u16::MAX) {
            put_u16(&mut boot_sector, 19, total_sectors as u16);
        } else {
            put_u32(&mut boot_sector, 32, total_sectors);
        }
        boot_sector[21] = 0xF8;
        put_u16(&mut boot_sector, 22, fat_size_sectors as u16);
        put_u16(&mut boot_sector, 24, 32);
        put_u16(&mut boot_sector, 26, 64);
        boot_sector[38] = 0x29;
        put_u32(&mut boot_sector, 39, 0x4F53_0001);
        boot_sector[43..54].copy_from_slice(b"OSVOLUME   ");
        boot_sector[54..62].copy_from_slice(b"FAT16   ");
        boot_sector[510] = 0x55;
        boot_sector[511] = 0xAA;
        device
            .write_sector(0, &boot_sector)
            .map_err(Error::Device)?;
        device.flush().map_err(Error::Device)?;

        Ok(())
    }

    pub fn mount<D: BlockDevice>(device: &mut D) -> Result<Self, Error<D::Error>> {
        let mut boot_sector = [0; SECTOR_SIZE];
        device
            .read_sector(0, &mut boot_sector)
            .map_err(Error::Device)?;
        if boot_sector.iter().all(|byte| *byte == 0) {
            return Err(Error::Unformatted);
        }
        if boot_sector[510] != 0x55 || boot_sector[511] != 0xAA {
            return Err(Error::InvalidBootSector);
        }

        let bytes_per_sector = get_u16(&boot_sector, 11);
        let sectors_per_cluster = boot_sector[13];
        let reserved_sectors = u32::from(get_u16(&boot_sector, 14));
        let fat_count = boot_sector[16];
        let root_entry_count = get_u16(&boot_sector, 17);
        let total_sectors = match get_u16(&boot_sector, 19) {
            0 => get_u32(&boot_sector, 32),
            value => u32::from(value),
        };
        let fat_size_sectors = get_u16(&boot_sector, 22);

        if bytes_per_sector != SECTOR_SIZE as u16
            || sectors_per_cluster == 0
            || !sectors_per_cluster.is_power_of_two()
            || reserved_sectors == 0
            || !(1..=2).contains(&fat_count)
            || root_entry_count == 0
            || fat_size_sectors == 0
            || total_sectors == 0
            || u64::from(total_sectors) > device.sector_count()
        {
            return Err(Error::InvalidGeometry);
        }

        let root_dir_sectors = (u32::from(root_entry_count) * 32).div_ceil(SECTOR_SIZE as u32);
        let root_dir_start = reserved_sectors
            .checked_add(u32::from(fat_count) * u32::from(fat_size_sectors))
            .ok_or(Error::InvalidGeometry)?;
        let data_start = root_dir_start
            .checked_add(root_dir_sectors)
            .ok_or(Error::InvalidGeometry)?;
        if data_start >= total_sectors {
            return Err(Error::InvalidGeometry);
        }
        let cluster_count = (total_sectors - data_start) / u32::from(sectors_per_cluster);
        if !(FAT16_MIN_CLUSTERS..=FAT16_MAX_CLUSTERS).contains(&cluster_count) {
            return Err(Error::UnsupportedVolume);
        }
        let fat_entries = u32::from(fat_size_sectors) * SECTOR_SIZE as u32 / 2;
        if fat_entries < cluster_count + 2 {
            return Err(Error::InvalidGeometry);
        }

        let mut fat_header = [0; SECTOR_SIZE];
        device
            .read_sector(u64::from(reserved_sectors), &mut fat_header)
            .map_err(Error::Device)?;
        if fat_header[0] != boot_sector[21] || get_u16(&fat_header, 2) < 0xFFF8 {
            return Err(Error::InvalidGeometry);
        }

        let mut filesystem = Self {
            total_sectors,
            sectors_per_cluster,
            fat_count,
            fat_size_sectors,
            root_dir_start,
            root_dir_sectors,
            data_start,
            cluster_count,
            next_free_cluster: 2,
            reclaimed_clusters: 0,
        };
        filesystem.reclaimed_clusters = filesystem.reclaim_orphaned_clusters(device)?;
        Ok(filesystem)
    }

    pub fn reclaimed_clusters(&self) -> u32 {
        self.reclaimed_clusters
    }

    fn reclaim_orphaned_clusters<D: BlockDevice>(
        &self,
        device: &mut D,
    ) -> Result<u32, Error<D::Error>> {
        let cluster_count = usize::try_from(self.cluster_count).map_err(|_| Error::OutOfMemory)?;
        let bitmap_length = cluster_count.div_ceil(8);
        let mut reachable = Vec::new();
        reachable
            .try_reserve_exact(bitmap_length)
            .map_err(|_| Error::OutOfMemory)?;
        reachable.resize(bitmap_length, 0);

        let mut queued_directories = Vec::new();
        queued_directories
            .try_reserve_exact(bitmap_length)
            .map_err(|_| Error::OutOfMemory)?;
        queued_directories.resize(bitmap_length, 0);

        let mut directories = Vec::new();
        directories
            .try_reserve_exact(cluster_count)
            .map_err(|_| Error::OutOfMemory)?;

        for sector_offset in 0..self.root_dir_sectors {
            if self.scan_recovery_directory_sector(
                device,
                self.root_dir_start + sector_offset,
                &mut reachable,
                &mut queued_directories,
                &mut directories,
            )? {
                break;
            }
        }

        while let Some(first_cluster) = directories.pop() {
            let mut cluster = first_cluster;
            let mut chain_ended = false;
            let mut entries_ended = false;
            for _ in 0..self.cluster_count {
                self.mark_reachable_cluster(cluster, &mut reachable)?;
                let first_sector = self.cluster_lba(cluster)?;
                for sector_offset in 0..u32::from(self.sectors_per_cluster) {
                    if !entries_ended
                        && self.scan_recovery_directory_sector(
                            device,
                            first_sector + sector_offset,
                            &mut reachable,
                            &mut queued_directories,
                            &mut directories,
                        )?
                    {
                        entries_ended = true;
                    }
                }

                let next = self.read_fat_entry(device, cluster)?;
                if next >= 0xFFF8 {
                    chain_ended = true;
                    break;
                }
                if next < 2 || next >= FAT16_RESERVED_START {
                    return Err(Error::CorruptFat);
                }
                self.validate_cluster(next)?;
                cluster = next;
            }
            if !chain_ended {
                return Err(Error::CorruptFat);
            }
        }

        let mut orphaned_clusters = 0u32;
        for fat_sector_offset in 0..u32::from(self.fat_size_sectors) {
            let mut fat_sector = [0; SECTOR_SIZE];
            device
                .read_sector(
                    u64::from(RESERVED_SECTORS + fat_sector_offset),
                    &mut fat_sector,
                )
                .map_err(Error::Device)?;
            for entry_index in 0..SECTOR_SIZE / 2 {
                let cluster = fat_sector_offset * (SECTOR_SIZE / 2) as u32 + entry_index as u32;
                if cluster < 2 || cluster > self.cluster_count + 1 {
                    continue;
                }
                let value = get_u16(&fat_sector, entry_index * 2);
                let reachable = bitmap_contains(&reachable, cluster - 2);
                if reachable {
                    if value == 0 || !self.is_valid_fat_value(value) {
                        return Err(Error::CorruptFat);
                    }
                } else if value == 0 || value == 0xFFF7 {
                    continue;
                } else if self.is_valid_fat_value(value) {
                    orphaned_clusters =
                        orphaned_clusters.checked_add(1).ok_or(Error::CorruptFat)?;
                } else {
                    return Err(Error::CorruptFat);
                }
            }
        }
        if orphaned_clusters == 0 {
            return Ok(0);
        }

        for fat_sector_offset in 0..u32::from(self.fat_size_sectors) {
            let mut fat_sector = [0; SECTOR_SIZE];
            device
                .read_sector(
                    u64::from(RESERVED_SECTORS + fat_sector_offset),
                    &mut fat_sector,
                )
                .map_err(Error::Device)?;
            let mut changed = false;
            for entry_index in 0..SECTOR_SIZE / 2 {
                let cluster = fat_sector_offset * (SECTOR_SIZE / 2) as u32 + entry_index as u32;
                if cluster < 2 || cluster > self.cluster_count + 1 {
                    continue;
                }
                if bitmap_contains(&reachable, cluster - 2) {
                    continue;
                }
                let value = get_u16(&fat_sector, entry_index * 2);
                if value != 0 && value != 0xFFF7 {
                    put_u16(&mut fat_sector, entry_index * 2, 0);
                    changed = true;
                }
            }
            if changed {
                for fat_index in (0..self.fat_count).rev() {
                    let lba = RESERVED_SECTORS
                        + u32::from(fat_index) * u32::from(self.fat_size_sectors)
                        + fat_sector_offset;
                    device
                        .write_sector(u64::from(lba), &fat_sector)
                        .map_err(Error::Device)?;
                }
                device.flush().map_err(Error::Device)?;
            }
        }
        Ok(orphaned_clusters)
    }

    fn scan_recovery_directory_sector<D: BlockDevice>(
        &self,
        device: &mut D,
        sector_lba: u32,
        reachable: &mut [u8],
        queued_directories: &mut [u8],
        directories: &mut Vec<u16>,
    ) -> Result<bool, Error<D::Error>> {
        let mut sector = [0; SECTOR_SIZE];
        device
            .read_sector(u64::from(sector_lba), &mut sector)
            .map_err(Error::Device)?;
        for entry in sector.chunks_exact(32) {
            if entry[0] == 0 {
                return Ok(true);
            }
            if entry[0] == 0xE5 || entry[11] & 0x08 != 0 || entry[11] & 0x0F == 0x0F {
                continue;
            }
            if entry[..11] == *b".          " || entry[..11] == *b"..         " {
                continue;
            }

            let first_cluster = get_u16(entry, 26);
            if is_directory_entry(entry) {
                self.validate_cluster(first_cluster)?;
                let directory_index = u32::from(first_cluster) - 2;
                if bitmap_contains(queued_directories, directory_index) {
                    return Err(Error::CorruptFat);
                }
                bitmap_mark(queued_directories, directory_index);
                directories.push(first_cluster);
                continue;
            }

            let size = get_u32(entry, 28);
            let maximum_size = u64::from(self.cluster_count)
                * u64::from(self.sectors_per_cluster)
                * SECTOR_SIZE as u64;
            if u64::from(size) > maximum_size || (size != 0 && first_cluster == 0) {
                return Err(Error::CorruptFat);
            }
            if first_cluster != 0 {
                let cluster_size = u64::from(self.sectors_per_cluster) * SECTOR_SIZE as u64;
                let required_clusters = u64::from(size).div_ceil(cluster_size);
                self.mark_file_chain(device, first_cluster, required_clusters, reachable)?;
            }
        }
        Ok(false)
    }

    fn mark_file_chain<D: BlockDevice>(
        &self,
        device: &mut D,
        first_cluster: u16,
        required_clusters: u64,
        reachable: &mut [u8],
    ) -> Result<(), Error<D::Error>> {
        let mut cluster = first_cluster;
        for chain_length in 1..=self.cluster_count {
            self.mark_reachable_cluster(cluster, reachable)?;
            let next = self.read_fat_entry(device, cluster)?;
            if next >= 0xFFF8 {
                if u64::from(chain_length) < required_clusters {
                    return Err(Error::CorruptFat);
                }
                return Ok(());
            }
            if next < 2 || next >= FAT16_RESERVED_START {
                return Err(Error::CorruptFat);
            }
            self.validate_cluster(next)?;
            cluster = next;
        }
        Err(Error::CorruptFat)
    }

    fn mark_reachable_cluster<E>(
        &self,
        cluster: u16,
        reachable: &mut [u8],
    ) -> Result<(), Error<E>> {
        self.validate_cluster(cluster)?;
        let cluster_index = u32::from(cluster) - 2;
        if bitmap_contains(reachable, cluster_index) {
            return Err(Error::CorruptFat);
        }
        bitmap_mark(reachable, cluster_index);
        Ok(())
    }

    fn is_valid_fat_value(&self, value: u16) -> bool {
        (u32::from(value) >= 2 && u32::from(value) <= self.cluster_count + 1) || value >= 0xFFF8
    }
}
