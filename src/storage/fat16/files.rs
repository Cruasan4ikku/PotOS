use super::*;

impl Fat16 {
    pub fn read_at<D: BlockDevice>(
        &self,
        device: &mut D,
        file: &FileInfo,
        offset: u32,
        output: &mut [u8],
    ) -> Result<usize, Error<D::Error>> {
        if output.is_empty() || offset >= file.size {
            return Ok(0);
        }
        let length = output
            .len()
            .min(usize::try_from(file.size - offset).map_err(|_| Error::FileTooLarge)?);
        let cluster_size = u32::from(self.sectors_per_cluster) * SECTOR_SIZE as u32;
        let mut cached_fat_sector_lba = u32::MAX;
        let mut cached_fat_sector = [0; SECTOR_SIZE];
        let mut cluster_index = offset / cluster_size;
        let mut cluster = file.first_cluster;
        if cluster == 0 {
            return Err(Error::CorruptFat);
        }
        self.validate_cluster(cluster)?;
        while cluster_index != 0 {
            cluster = self.next_cluster_with_cache(
                device,
                cluster,
                &mut cached_fat_sector_lba,
                &mut cached_fat_sector,
            )?;
            cluster_index -= 1;
        }

        let mut file_offset = offset;
        let mut copied = 0;
        while copied < length {
            let cluster_offset = file_offset % cluster_size;
            let sector_offset = cluster_offset / SECTOR_SIZE as u32;
            let sector_byte_offset = (cluster_offset % SECTOR_SIZE as u32) as usize;
            let lba = self.cluster_lba(cluster)? + sector_offset;
            let mut sector = [0; SECTOR_SIZE];
            device
                .read_sector(u64::from(lba), &mut sector)
                .map_err(Error::Device)?;
            let count = (length - copied).min(SECTOR_SIZE - sector_byte_offset);
            output[copied..copied + count]
                .copy_from_slice(&sector[sector_byte_offset..sector_byte_offset + count]);
            copied += count;
            file_offset += count as u32;
            if copied < length && file_offset % cluster_size == 0 {
                cluster = self.next_cluster_with_cache(
                    device,
                    cluster,
                    &mut cached_fat_sector_lba,
                    &mut cached_fat_sector,
                )?;
            }
        }
        Ok(copied)
    }

    pub fn append_file<D: BlockDevice>(
        &mut self,
        device: &mut D,
        file: &mut FileInfo,
        input: &[u8],
    ) -> Result<usize, Error<D::Error>> {
        if input.is_empty() {
            return Ok(0);
        }
        let size = usize::try_from(file.size).map_err(|_| Error::FileTooLarge)?;
        let remaining_size =
            usize::try_from(u32::MAX - file.size).map_err(|_| Error::FileTooLarge)?;
        if remaining_size == 0 {
            return Err(Error::FileTooLarge);
        }
        let mut directory_sector = [0; SECTOR_SIZE];
        device
            .read_sector(u64::from(file.directory_sector), &mut directory_sector)
            .map_err(Error::Device)?;
        let entry = &directory_sector[file.directory_offset..file.directory_offset + 32];
        if entry[..11] != file.name
            || !is_regular_file_entry(entry)
            || get_u16(entry, 26) != file.first_cluster
            || get_u32(entry, 28) != file.size
        {
            return Err(Error::CorruptFat);
        }
        let cluster_size = usize::from(self.sectors_per_cluster) * SECTOR_SIZE;
        let cluster_offset = size % cluster_size;
        let mut last_cluster = 0;
        if file.first_cluster != 0 {
            self.validate_cluster(file.first_cluster)?;
            last_cluster = file.first_cluster;
            if size != 0 {
                let last_cluster_index = (size - 1) / cluster_size;
                for _ in 0..last_cluster_index {
                    last_cluster = self.next_cluster(device, last_cluster)?;
                }
            }
        } else if size != 0 {
            return Err(Error::CorruptFat);
        }

        let needs_new_cluster = file.first_cluster == 0 || (size != 0 && cluster_offset == 0);
        if needs_new_cluster {
            let existing_tail = if size == 0 {
                None
            } else {
                let next = self.read_fat_entry(device, last_cluster)?;
                if next >= 0xFFF8 {
                    None
                } else {
                    self.validate_cluster(next)?;
                    if self.read_fat_entry(device, next)? < 0xFFF8 {
                        return Err(Error::CorruptFat);
                    }
                    Some(next)
                }
            };
            let allocated_here = existing_tail.is_none();
            let new_cluster = match existing_tail {
                Some(cluster) => cluster,
                None => self.find_free_cluster(device)?,
            };
            let count = input.len().min(SECTOR_SIZE).min(remaining_size);
            let mut sector = [0; SECTOR_SIZE];
            sector[..count].copy_from_slice(&input[..count]);
            let mut directory_entry_attempted = false;
            let setup = (|| {
                if allocated_here {
                    self.set_fat_entry(device, new_cluster, FAT16_END_OF_CHAIN)?;
                }
                let lba = self.cluster_lba(new_cluster)?;
                device
                    .write_sector(u64::from(lba), &sector)
                    .map_err(Error::Device)?;
                device.flush().map_err(Error::Device)?;
                if last_cluster != 0 && allocated_here {
                    self.set_fat_entry(device, last_cluster, new_cluster)?;
                }
                let first_cluster = if file.first_cluster == 0 {
                    new_cluster
                } else {
                    file.first_cluster
                };
                directory_entry_attempted = true;
                self.update_directory_entry(device, file, first_cluster, file.size + count as u32)
                    .and_then(|()| device.flush().map_err(Error::Device))
            })();
            if let Err(error) = setup {
                if directory_entry_attempted {
                    if self.refresh_file_info(device, file).is_err() {
                        return Err(Error::CommitStateUnknown);
                    }
                    return Err(error);
                }
                if !allocated_here {
                    return Err(error);
                }
                let rollback = if last_cluster == 0 {
                    Ok(())
                } else {
                    self.set_fat_entry(device, last_cluster, FAT16_END_OF_CHAIN)
                };
                if rollback.is_err() || self.set_fat_entry(device, new_cluster, 0).is_err() {
                    return Err(Error::RollbackFailed);
                }
                return Err(error);
            }
            if file.first_cluster == 0 {
                file.first_cluster = new_cluster;
            }
            file.size += count as u32;
            return Ok(count);
        }

        let sector_offset = cluster_offset / SECTOR_SIZE;
        let sector_byte_offset = cluster_offset % SECTOR_SIZE;
        let count = input
            .len()
            .min(SECTOR_SIZE - sector_byte_offset)
            .min(remaining_size);
        let lba = self.cluster_lba(last_cluster)? + sector_offset as u32;
        let mut sector = [0; SECTOR_SIZE];
        if sector_byte_offset != 0 {
            device
                .read_sector(u64::from(lba), &mut sector)
                .map_err(Error::Device)?;
        }
        sector[sector_byte_offset..sector_byte_offset + count].copy_from_slice(&input[..count]);
        device
            .write_sector(u64::from(lba), &sector)
            .map_err(Error::Device)?;
        device.flush().map_err(Error::Device)?;
        let new_size = file.size + count as u32;
        if let Err(error) = self.update_directory_entry(device, file, file.first_cluster, new_size)
        {
            if self.refresh_file_info(device, file).is_err() {
                return Err(Error::CommitStateUnknown);
            }
            return Err(error);
        }
        file.size = new_size;
        if let Err(error) = device.flush().map_err(Error::Device) {
            if self.refresh_file_info(device, file).is_err() {
                return Err(Error::CommitStateUnknown);
            }
            return Err(error);
        }
        Ok(count)
    }

    pub fn read_file<D: BlockDevice>(
        &self,
        device: &mut D,
        name: &str,
        output: &mut [u8],
    ) -> Result<usize, Error<D::Error>> {
        let file = self.open_file(device, name)?;
        if file.size as usize > output.len() {
            return Err(Error::BufferTooSmall);
        }
        self.read_at(device, &file, 0, output)
    }

    pub fn write_file<D: BlockDevice>(
        &mut self,
        device: &mut D,
        name: &str,
        data: &[u8],
    ) -> Result<(), Error<D::Error>> {
        if data.len() > u32::MAX as usize {
            return Err(Error::FileTooLarge);
        }
        let (directory, short_name) = self.resolve_parent(device, name)?;
        let slots = self.find_directory_slots_for_create(device, directory, &short_name)?;
        let slot = slots.existing.or(slots.free).ok_or(Error::DirectoryFull)?;
        if slot.is_directory {
            return Err(Error::NotRegularFile);
        }
        let required_clusters = data
            .len()
            .div_ceil(usize::from(self.sectors_per_cluster) * SECTOR_SIZE);
        if required_clusters > self.cluster_count as usize {
            return Err(Error::NoSpace);
        }

        let old_first_cluster = slot.first_cluster;
        let mut first_cluster = 0u16;
        let mut previous_cluster = 0u16;
        let mut orphan_cluster = 0u16;
        let mut directory_entry_attempted = false;
        let write_result = (|| {
            for cluster_index in 0..required_clusters {
                let cluster = self.find_free_cluster(device)?;
                orphan_cluster = cluster;
                self.set_fat_entry(device, cluster, FAT16_END_OF_CHAIN)?;
                if first_cluster == 0 {
                    first_cluster = cluster;
                    orphan_cluster = 0;
                } else {
                    self.set_fat_entry(device, previous_cluster, cluster)?;
                    orphan_cluster = 0;
                }

                let cluster_lba = self.cluster_lba(cluster)?;
                let cluster_start =
                    cluster_index * usize::from(self.sectors_per_cluster) * SECTOR_SIZE;
                for sector_offset in 0..u32::from(self.sectors_per_cluster) {
                    let mut sector = [0; SECTOR_SIZE];
                    let data_start = cluster_start + sector_offset as usize * SECTOR_SIZE;
                    if data_start < data.len() {
                        let length = (data.len() - data_start).min(SECTOR_SIZE);
                        sector[..length].copy_from_slice(&data[data_start..data_start + length]);
                    }
                    device
                        .write_sector(u64::from(cluster_lba + sector_offset), &sector)
                        .map_err(Error::Device)?;
                }
                previous_cluster = cluster;
            }
            device.flush().map_err(Error::Device)?;

            let mut directory_sector = [0; SECTOR_SIZE];
            device
                .read_sector(u64::from(slot.sector), &mut directory_sector)
                .map_err(Error::Device)?;
            let entry = &mut directory_sector[slot.offset..slot.offset + 32];
            entry.fill(0);
            entry[..11].copy_from_slice(&short_name);
            entry[11] = 0x20;
            put_u16(entry, 24, 0x0021);
            put_u16(entry, 26, first_cluster);
            put_u32(entry, 28, data.len() as u32);
            directory_entry_attempted = true;
            device
                .write_sector(u64::from(slot.sector), &directory_sector)
                .map_err(Error::Device)?;
            device.flush().map_err(Error::Device)
        })();

        if let Err(error) = write_result {
            if directory_entry_attempted {
                return Err(error);
            }
            if orphan_cluster != 0 && self.set_fat_entry(device, orphan_cluster, 0).is_err() {
                return Err(Error::RollbackFailed);
            }
            if first_cluster != 0 && self.free_chain(device, first_cluster).is_err() {
                return Err(Error::RollbackFailed);
            }
            return Err(error);
        }

        if old_first_cluster != 0 && self.free_chain(device, old_first_cluster).is_err() {
            return Err(Error::CorruptFat);
        }
        device.flush().map_err(Error::Device)?;
        Ok(())
    }
}
