use super::*;

impl Fat16 {
    pub fn space_usage<D: BlockDevice>(
        &self,
        device: &mut D,
    ) -> Result<(u64, u64), Error<D::Error>> {
        let mut allocated_clusters = 0u64;
        let last_cluster = self.cluster_count + 1;
        let mut sector = [0; SECTOR_SIZE];
        for offset in 0..u32::from(self.fat_size_sectors) {
            device
                .read_sector(u64::from(RESERVED_SECTORS + offset), &mut sector)
                .map_err(Error::Device)?;
            for entry in 0..SECTOR_SIZE / 2 {
                let cluster = offset * (SECTOR_SIZE / 2) as u32 + entry as u32;
                if cluster < 2 {
                    continue;
                }
                if cluster > last_cluster {
                    break;
                }
                if get_u16(&sector, entry * 2) != 0 {
                    allocated_clusters += 1;
                }
            }
        }

        let cluster_size = u64::from(self.sectors_per_cluster) * SECTOR_SIZE as u64;
        let used_bytes = allocated_clusters.saturating_mul(cluster_size);
        let total_bytes = u64::from(self.total_sectors) * SECTOR_SIZE as u64;
        Ok((used_bytes, total_bytes))
    }

    pub(super) fn find_free_cluster<D: BlockDevice>(
        &mut self,
        device: &mut D,
    ) -> Result<u16, Error<D::Error>> {
        let start = self.next_free_cluster;
        for offset in 0..self.cluster_count {
            let cluster = 2 + (start - 2 + offset) % self.cluster_count;
            if self.read_fat_entry(device, cluster as u16)? == 0 {
                self.next_free_cluster = if cluster == self.cluster_count + 1 {
                    2
                } else {
                    cluster + 1
                };
                return Ok(cluster as u16);
            }
        }
        Err(Error::NoSpace)
    }

    pub(super) fn read_fat_entry<D: BlockDevice>(
        &self,
        device: &mut D,
        cluster: u16,
    ) -> Result<u16, Error<D::Error>> {
        self.validate_cluster(cluster)?;
        let byte_offset = u32::from(cluster) * 2;
        let sector_lba = RESERVED_SECTORS + byte_offset / SECTOR_SIZE as u32;
        let offset = (byte_offset % SECTOR_SIZE as u32) as usize;
        let mut sector = [0; SECTOR_SIZE];
        device
            .read_sector(u64::from(sector_lba), &mut sector)
            .map_err(Error::Device)?;
        Ok(get_u16(&sector, offset))
    }

    pub(super) fn set_fat_entry<D: BlockDevice>(
        &self,
        device: &mut D,
        cluster: u16,
        value: u16,
    ) -> Result<(), Error<D::Error>> {
        self.validate_cluster(cluster)?;
        let byte_offset = u32::from(cluster) * 2;
        let sector_offset = byte_offset / SECTOR_SIZE as u32;
        let offset = (byte_offset % SECTOR_SIZE as u32) as usize;
        for fat_index in (0..self.fat_count).rev() {
            let sector_lba = RESERVED_SECTORS
                + u32::from(fat_index) * u32::from(self.fat_size_sectors)
                + sector_offset;
            let mut sector = [0; SECTOR_SIZE];
            device
                .read_sector(u64::from(sector_lba), &mut sector)
                .map_err(Error::Device)?;
            put_u16(&mut sector, offset, value);
            device
                .write_sector(u64::from(sector_lba), &sector)
                .map_err(Error::Device)?;
        }
        device.flush().map_err(Error::Device)
    }

    pub(super) fn next_cluster<D: BlockDevice>(
        &self,
        device: &mut D,
        cluster: u16,
    ) -> Result<u16, Error<D::Error>> {
        let next = self.read_fat_entry(device, cluster)?;
        self.validate_next_cluster(next)
    }

    pub(super) fn next_cluster_with_cache<D: BlockDevice>(
        &self,
        device: &mut D,
        cluster: u16,
        cached_sector_lba: &mut u32,
        cached_sector: &mut [u8; SECTOR_SIZE],
    ) -> Result<u16, Error<D::Error>> {
        let next =
            self.read_fat_entry_with_cache(device, cluster, cached_sector_lba, cached_sector)?;
        self.validate_next_cluster(next)
    }

    fn validate_next_cluster<E>(&self, next: u16) -> Result<u16, Error<E>> {
        if next < 2 || next >= FAT16_RESERVED_START {
            return Err(Error::CorruptFat);
        }
        self.validate_cluster(next)?;
        Ok(next)
    }

    fn read_fat_entry_with_cache<D: BlockDevice>(
        &self,
        device: &mut D,
        cluster: u16,
        cached_sector_lba: &mut u32,
        cached_sector: &mut [u8; SECTOR_SIZE],
    ) -> Result<u16, Error<D::Error>> {
        self.validate_cluster(cluster)?;
        let byte_offset = u32::from(cluster) * 2;
        let sector_lba = RESERVED_SECTORS + byte_offset / SECTOR_SIZE as u32;
        if *cached_sector_lba != sector_lba {
            device
                .read_sector(u64::from(sector_lba), cached_sector)
                .map_err(Error::Device)?;
            *cached_sector_lba = sector_lba;
        }
        let offset = (byte_offset % SECTOR_SIZE as u32) as usize;
        Ok(get_u16(cached_sector, offset))
    }

    pub(super) fn free_chain<D: BlockDevice>(
        &self,
        device: &mut D,
        mut cluster: u16,
    ) -> Result<(), Error<D::Error>> {
        for _ in 0..self.cluster_count {
            self.validate_cluster(cluster)?;
            let next = self.read_fat_entry(device, cluster)?;
            if next != 0 && next < 2 {
                return Err(Error::CorruptFat);
            }
            if next >= FAT16_RESERVED_START && next < 0xFFF8 {
                return Err(Error::CorruptFat);
            }
            self.set_fat_entry(device, cluster, 0)?;
            if next >= 0xFFF8 {
                return Ok(());
            }
            self.validate_cluster(next)?;
            cluster = next;
        }
        Err(Error::CorruptFat)
    }

    pub(super) fn validate_cluster<E>(&self, cluster: u16) -> Result<(), Error<E>> {
        if u32::from(cluster) < 2 || u32::from(cluster) > self.cluster_count + 1 {
            return Err(Error::CorruptFat);
        }
        Ok(())
    }

    pub(super) fn cluster_lba<E>(&self, cluster: u16) -> Result<u32, Error<E>> {
        self.validate_cluster(cluster)?;
        self.data_start
            .checked_add((u32::from(cluster) - 2) * u32::from(self.sectors_per_cluster))
            .filter(|lba| lba + u32::from(self.sectors_per_cluster) <= self.total_sectors)
            .ok_or(Error::CorruptFat)
    }
}
