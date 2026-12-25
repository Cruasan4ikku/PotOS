use super::parse::{read_u16, read_u32, read_u64};
use super::*;

impl<'file> ElfImage<'file> {
    pub(super) fn build_dynamic_info(&self, tags: DynamicTags) -> Result<DynamicInfo, Error> {
        let symbol_fields = (
            tags.hash_address,
            tags.string_table_address,
            tags.string_table_size,
            tags.symbol_table_address,
            tags.symbol_entry_size,
        );
        let (hash_address, string_address, string_size, symbol_address, symbol_entry_size) =
            match symbol_fields {
                (None, None, None, None, None) => (None, None, None, None, None),
                (Some(hash), Some(strings), Some(size), Some(symbols), Some(entry_size)) => (
                    Some(hash),
                    Some(strings),
                    Some(size),
                    Some(symbols),
                    Some(entry_size),
                ),
                _ => return Err(Error::InvalidDynamicSymbolTable),
            };

        let (
            string_table_file_offset,
            string_table_size,
            symbol_table_file_offset,
            symbol_count,
            hash_table_file_offset,
            hash_bucket_count,
        ) = if let (
            Some(hash_address),
            Some(string_address),
            Some(string_size),
            Some(symbol_address),
            Some(symbol_entry_size),
        ) = (
            hash_address,
            string_address,
            string_size,
            symbol_address,
            symbol_entry_size,
        ) {
            if string_size == 0
                || string_size > MAX_DYNAMIC_STRINGS
                || symbol_entry_size != SYMBOL_ENTRY_SIZE
            {
                return Err(Error::InvalidDynamicSymbolTable);
            }
            let string_table_file_offset =
                self.file_offset_for_virtual(string_address, string_size)?;
            if self.bytes[string_table_file_offset] != 0 {
                return Err(Error::InvalidDynamicSymbolTable);
            }
            let hash_header_offset = self.file_offset_for_virtual(hash_address, 8)?;
            let bucket_count = usize::try_from(read_u32(self.bytes, hash_header_offset)?)
                .map_err(|_| Error::InvalidDynamicSymbolTable)?;
            let symbol_count = usize::try_from(read_u32(self.bytes, hash_header_offset + 4)?)
                .map_err(|_| Error::InvalidDynamicSymbolTable)?;
            if bucket_count == 0
                || bucket_count > MAX_DYNAMIC_SYMBOLS
                || symbol_count == 0
                || symbol_count > MAX_DYNAMIC_SYMBOLS
            {
                return Err(Error::InvalidDynamicSymbolTable);
            }
            let hash_size = 8usize
                .checked_add(
                    bucket_count
                        .checked_add(symbol_count)
                        .and_then(|count| count.checked_mul(4))
                        .ok_or(Error::InvalidDynamicSymbolTable)?,
                )
                .ok_or(Error::InvalidDynamicSymbolTable)?;
            let hash_table_file_offset = self.file_offset_for_virtual(hash_address, hash_size)?;
            let bucket_start = hash_table_file_offset + 8;
            let chain_start = bucket_start + bucket_count * 4;
            for index in 0..bucket_count {
                let value = read_u32(self.bytes, bucket_start + index * 4)? as usize;
                if value >= symbol_count {
                    return Err(Error::InvalidDynamicSymbolTable);
                }
            }
            for index in 0..symbol_count {
                let value = read_u32(self.bytes, chain_start + index * 4)? as usize;
                if value >= symbol_count {
                    return Err(Error::InvalidDynamicSymbolTable);
                }
            }
            let symbol_table_size = symbol_count
                .checked_mul(SYMBOL_ENTRY_SIZE)
                .ok_or(Error::InvalidDynamicSymbolTable)?;
            let symbol_table_file_offset =
                self.file_offset_for_virtual(symbol_address, symbol_table_size)?;
            (
                string_table_file_offset,
                string_size,
                symbol_table_file_offset,
                symbol_count,
                hash_table_file_offset,
                bucket_count,
            )
        } else {
            (0, 0, 0, 0, 0, 0)
        };

        let info = DynamicInfo {
            string_table_file_offset,
            string_table_size,
            symbol_table_file_offset,
            symbol_count,
            hash_table_file_offset,
            hash_bucket_count,
            needed_name_offset: tags.needed_name_offset,
            soname_offset: tags.soname_offset,
        };
        if info.needed_name_offset.is_some() && info.symbol_count == 0 {
            return Err(Error::InvalidDynamicSymbolTable);
        }
        if let Some(offset) = info.needed_name_offset {
            validate_library_name(self.dynamic_string(&info, offset)?)?;
        }
        if let Some(offset) = info.soname_offset {
            validate_library_name(self.dynamic_string(&info, offset)?)?;
        }
        Ok(info)
    }

    pub(super) fn dynamic_string<'image>(
        &'image self,
        dynamic: &DynamicInfo,
        offset: usize,
    ) -> Result<&'image [u8], Error> {
        if offset >= dynamic.string_table_size {
            return Err(Error::InvalidDynamicSymbolTable);
        }
        let start = dynamic
            .string_table_file_offset
            .checked_add(offset)
            .ok_or(Error::InvalidDynamicSymbolTable)?;
        let table_end = dynamic
            .string_table_file_offset
            .checked_add(dynamic.string_table_size)
            .ok_or(Error::InvalidDynamicSymbolTable)?;
        let tail = self
            .bytes
            .get(start..table_end)
            .ok_or(Error::InvalidDynamicSymbolTable)?;
        let end = tail
            .iter()
            .position(|byte| *byte == 0)
            .ok_or(Error::InvalidDynamicSymbolTable)?;
        Ok(&tail[..end])
    }

    pub(super) fn symbol_name(&self, symbol_index: usize) -> Result<&[u8], Error> {
        let dynamic = self
            .dynamic
            .as_ref()
            .ok_or(Error::InvalidDynamicSymbolTable)?;
        if symbol_index >= dynamic.symbol_count {
            return Err(Error::InvalidDynamicSymbolTable);
        }
        let symbol_offset = dynamic
            .symbol_table_file_offset
            .checked_add(
                symbol_index
                    .checked_mul(SYMBOL_ENTRY_SIZE)
                    .ok_or(Error::InvalidDynamicSymbolTable)?,
            )
            .ok_or(Error::InvalidDynamicSymbolTable)?;
        let name_offset = usize::try_from(read_u32(self.bytes, symbol_offset)?)
            .map_err(|_| Error::InvalidDynamicSymbolTable)?;
        self.dynamic_string(dynamic, name_offset)
    }

    pub(super) fn symbol_type(&self, symbol_index: usize) -> Result<u8, Error> {
        let dynamic = self
            .dynamic
            .as_ref()
            .ok_or(Error::InvalidDynamicSymbolTable)?;
        if symbol_index == 0 || symbol_index >= dynamic.symbol_count {
            return Err(Error::InvalidDynamicSymbolTable);
        }
        let symbol_offset = dynamic
            .symbol_table_file_offset
            .checked_add(
                symbol_index
                    .checked_mul(SYMBOL_ENTRY_SIZE)
                    .ok_or(Error::InvalidDynamicSymbolTable)?,
            )
            .ok_or(Error::InvalidDynamicSymbolTable)?;
        let info = *self
            .bytes
            .get(symbol_offset + 4)
            .ok_or(Error::InvalidDynamicSymbolTable)?;
        let other = *self
            .bytes
            .get(symbol_offset + 5)
            .ok_or(Error::InvalidDynamicSymbolTable)?;
        let section = read_u16(self.bytes, symbol_offset + 6)?;
        let symbol_type = info & 0x0F;
        if info >> 4 != STB_GLOBAL
            || other & 0x03 != STV_DEFAULT
            || section != SHN_UNDEF
            || !matches!(symbol_type, STT_FUNC | STT_OBJECT)
        {
            return Err(Error::UnsupportedDynamicSymbol);
        }
        Ok(symbol_type)
    }

    pub(super) fn resolve_symbol(&self, name: &[u8], expected_type: u8) -> Result<u64, Error> {
        let dynamic = self
            .dynamic
            .as_ref()
            .filter(|dynamic| dynamic.symbol_count != 0 && dynamic.hash_bucket_count != 0)
            .ok_or(Error::InvalidDynamicSymbolTable)?;
        let hash = elf_hash(name);
        let bucket_index = (hash as usize) % dynamic.hash_bucket_count;
        let bucket_offset = dynamic
            .hash_table_file_offset
            .checked_add(8 + bucket_index * 4)
            .ok_or(Error::InvalidDynamicSymbolTable)?;
        let chain_start = dynamic
            .hash_table_file_offset
            .checked_add(8 + dynamic.hash_bucket_count * 4)
            .ok_or(Error::InvalidDynamicSymbolTable)?;
        let mut symbol_index = read_u32(self.bytes, bucket_offset)? as usize;
        for _ in 0..dynamic.symbol_count {
            if symbol_index == 0 {
                return Err(Error::UnresolvedSymbol);
            }
            if symbol_index >= dynamic.symbol_count {
                return Err(Error::InvalidDynamicSymbolTable);
            }
            if self.symbol_name(symbol_index)? == name {
                let symbol_offset = dynamic
                    .symbol_table_file_offset
                    .checked_add(symbol_index * SYMBOL_ENTRY_SIZE)
                    .ok_or(Error::InvalidDynamicSymbolTable)?;
                let info = *self
                    .bytes
                    .get(symbol_offset + 4)
                    .ok_or(Error::InvalidDynamicSymbolTable)?;
                let other = *self
                    .bytes
                    .get(symbol_offset + 5)
                    .ok_or(Error::InvalidDynamicSymbolTable)?;
                let section = read_u16(self.bytes, symbol_offset + 6)?;
                let symbol_type = info & 0x0F;
                let value = read_u64(self.bytes, symbol_offset + 8)?;
                let size = read_u64(self.bytes, symbol_offset + 16)?;
                if info >> 4 != STB_GLOBAL
                    || other & 0x03 != STV_DEFAULT
                    || section == SHN_UNDEF
                    || symbol_type != expected_type
                {
                    return Err(Error::UnsupportedDynamicSymbol);
                }
                let symbol_end = value
                    .checked_add(size.max(1))
                    .ok_or(Error::InvalidDynamicSymbolTable)?;
                let segment = self.segments[..self.segment_count]
                    .iter()
                    .find(|segment| {
                        value >= segment.virtual_address
                            && symbol_end <= segment.virtual_address + segment.memory_size
                    })
                    .ok_or(Error::InvalidDynamicSymbolTable)?;
                if (symbol_type == STT_FUNC && segment.flags & PF_X == 0)
                    || (symbol_type == STT_OBJECT && segment.flags & PF_R == 0)
                {
                    return Err(Error::InvalidDynamicSymbolTable);
                }
                return value
                    .checked_add(self.load_bias)
                    .filter(|address| *address < USER_ADDRESS_LIMIT)
                    .ok_or(Error::InvalidDynamicSymbolTable);
            }
            let chain_offset = chain_start
                .checked_add(symbol_index * 4)
                .ok_or(Error::InvalidDynamicSymbolTable)?;
            symbol_index = read_u32(self.bytes, chain_offset)? as usize;
        }
        Err(Error::InvalidDynamicSymbolTable)
    }

    pub(super) fn file_offset_for_virtual(
        &self,
        address: u64,
        size: usize,
    ) -> Result<usize, Error> {
        let end = address
            .checked_add(size as u64)
            .ok_or(Error::InvalidDynamicSection)?;
        self.segments[..self.segment_count]
            .iter()
            .find_map(|segment| {
                let file_end = segment
                    .virtual_address
                    .checked_add(segment.file_size as u64)?;
                (address >= segment.virtual_address && end <= file_end)
                    .then(|| segment.file_offset + (address - segment.virtual_address) as usize)
            })
            .ok_or(Error::InvalidDynamicSection)
    }

    pub(super) fn validate_relocations(&self) -> Result<(), Error> {
        for index in 0..self.rela_count {
            let offset = self.rela_file_offset + index * RELA_ENTRY_SIZE;
            let target = read_u64(self.bytes, offset)?;
            let info = read_u64(self.bytes, offset + 8)?;
            let symbol_index = usize::try_from(info >> 32).map_err(|_| Error::InvalidRelocation)?;
            match info as u32 {
                R_X86_64_RELATIVE if symbol_index == 0 => {}
                R_X86_64_GLOB_DAT
                    if !self.shared_object
                        && symbol_index > 0
                        && self
                            .dynamic
                            .is_some_and(|dynamic| symbol_index < dynamic.symbol_count)
                        && read_u64(self.bytes, offset + 16)? == 0 =>
                {
                    self.symbol_type(symbol_index)?;
                    self.symbol_name(symbol_index)?;
                }
                _ => return Err(Error::UnsupportedRelocation),
            }
            let target_end = target.checked_add(8).ok_or(Error::InvalidRelocation)?;
            let target_segment = self.segments[..self.segment_count]
                .iter()
                .find(|segment| {
                    let memory_end = segment.virtual_address + segment.memory_size;
                    target >= segment.virtual_address && target_end <= memory_end
                })
                .ok_or(Error::InvalidRelocation)?;
            if target & 7 != 0
                || target_segment.flags & PF_W == 0
                || target_segment.flags & PF_X != 0
            {
                return Err(Error::InvalidRelocation);
            }
        }
        Ok(())
    }
}

pub(super) fn parse_dynamic_entries(
    bytes: &[u8],
    start: usize,
    end: usize,
) -> Result<DynamicTags, Error> {
    let size = end
        .checked_sub(start)
        .filter(|size| size % DYNAMIC_ENTRY_SIZE == 0)
        .ok_or(Error::InvalidDynamicSection)?;
    if size / DYNAMIC_ENTRY_SIZE > MAX_DYNAMIC_ENTRIES {
        return Err(Error::InvalidDynamicSection);
    }

    let mut tags = DynamicTags::EMPTY;
    let mut terminated = false;
    for offset in (start..end).step_by(DYNAMIC_ENTRY_SIZE) {
        let tag = read_u64(bytes, offset)? as i64;
        let value = read_u64(bytes, offset + 8)?;
        if tag == DT_NULL {
            terminated = true;
            break;
        }
        match tag {
            DT_NEEDED => {
                let name_offset =
                    usize::try_from(value).map_err(|_| Error::InvalidDependencyName)?;
                if tags.needed_name_offset.replace(name_offset).is_some() {
                    return Err(Error::TooManyDependencies);
                }
            }
            DT_RELA => {
                if tags.rela_address.replace(value).is_some() {
                    return Err(Error::InvalidDynamicSection);
                }
            }
            DT_RELASZ => {
                let size = usize::try_from(value).map_err(|_| Error::InvalidDynamicSection)?;
                if tags.rela_size.replace(size).is_some() {
                    return Err(Error::InvalidDynamicSection);
                }
            }
            DT_RELAENT => {
                let size = usize::try_from(value).map_err(|_| Error::InvalidDynamicSection)?;
                if tags.rela_entry_size.replace(size).is_some() {
                    return Err(Error::InvalidDynamicSection);
                }
            }
            DT_RELACOUNT => {
                let count = usize::try_from(value).map_err(|_| Error::InvalidDynamicSection)?;
                if tags.rela_count.replace(count).is_some() {
                    return Err(Error::InvalidDynamicSection);
                }
            }
            DT_HASH => {
                if tags.hash_address.replace(value).is_some() {
                    return Err(Error::InvalidDynamicSymbolTable);
                }
            }
            DT_STRTAB => {
                if tags.string_table_address.replace(value).is_some() {
                    return Err(Error::InvalidDynamicSymbolTable);
                }
            }
            DT_STRSZ => {
                let size = usize::try_from(value).map_err(|_| Error::InvalidDynamicSymbolTable)?;
                if tags.string_table_size.replace(size).is_some() {
                    return Err(Error::InvalidDynamicSymbolTable);
                }
            }
            DT_SYMTAB => {
                if tags.symbol_table_address.replace(value).is_some() {
                    return Err(Error::InvalidDynamicSymbolTable);
                }
            }
            DT_SYMENT => {
                let size = usize::try_from(value).map_err(|_| Error::InvalidDynamicSymbolTable)?;
                if tags.symbol_entry_size.replace(size).is_some() {
                    return Err(Error::InvalidDynamicSymbolTable);
                }
            }
            DT_SONAME => {
                let name_offset =
                    usize::try_from(value).map_err(|_| Error::InvalidDynamicSymbolTable)?;
                if tags.soname_offset.replace(name_offset).is_some() {
                    return Err(Error::InvalidDynamicSymbolTable);
                }
            }
            DT_FLAGS if value & DF_TEXTREL != 0 => {
                return Err(Error::UnsupportedDynamicFeatures);
            }
            DT_FLAGS if value & !0x0B != 0 => {
                return Err(Error::UnsupportedDynamicFeatures);
            }
            DT_FLAGS | DT_GNU_HASH => {}
            DT_DEBUG if value == 0 => {}
            DT_FLAGS_1 if value & !(DF_1_PIE | DF_1_NOW) != 0 => {
                return Err(Error::UnsupportedDynamicFeatures);
            }
            DT_FLAGS_1 => {}
            _ => return Err(Error::UnsupportedDynamicFeatures),
        }
    }
    if !terminated {
        return Err(Error::InvalidDynamicSection);
    }
    Ok(tags)
}

fn elf_hash(name: &[u8]) -> u32 {
    let mut hash = 0u32;
    for byte in name {
        hash = hash.wrapping_shl(4).wrapping_add(u32::from(*byte));
        let high = hash & 0xF000_0000;
        if high != 0 {
            hash ^= high >> 24;
            hash &= !high;
        }
    }
    hash
}

pub fn validate_library_name(name: &[u8]) -> Result<(), Error> {
    if !(7..=64).contains(&name.len())
        || !name.starts_with(b"lib")
        || !name.ends_with(b".so")
        || name.windows(2).any(|window| window == b"..")
        || name
            .iter()
            .any(|byte| !byte.is_ascii_alphanumeric() && !matches!(*byte, b'-' | b'_' | b'.'))
    {
        return Err(Error::InvalidDependencyName);
    }
    Ok(())
}
