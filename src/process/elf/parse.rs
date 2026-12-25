use crate::memory::PAGE_SIZE;

use super::dynamic::parse_dynamic_entries;
use super::*;

impl<'file> ElfImage<'file> {
    pub fn parse(bytes: &'file [u8]) -> Result<Self, Error> {
        Self::parse_image(bytes, PIE_LOAD_BASE, false)
    }

    pub fn parse_shared_object(bytes: &'file [u8]) -> Result<Self, Error> {
        Self::parse_image(bytes, SHARED_LOAD_BASE, true)
    }

    fn parse_image(bytes: &'file [u8], load_base: u64, shared_object: bool) -> Result<Self, Error> {
        if bytes.len() < ELF_HEADER_SIZE
            || &bytes[..4] != b"\x7FELF"
            || bytes[4] != 2
            || bytes[5] != 1
            || bytes[6] != 1
        {
            return Err(Error::InvalidHeader);
        }
        let elf_type = read_u16(bytes, 16)?;
        if !matches!(elf_type, ET_EXEC | ET_DYN)
            || (shared_object && elf_type != ET_DYN)
            || read_u16(bytes, 18)? != 62
            || read_u32(bytes, 20)? != 1
            || read_u16(bytes, 52)? as usize != ELF_HEADER_SIZE
        {
            return Err(Error::UnsupportedElf);
        }

        let entry = read_u64(bytes, 24)?;
        let program_header_offset =
            usize::try_from(read_u64(bytes, 32)?).map_err(|_| Error::MalformedProgramHeaders)?;
        let program_header_size = usize::from(read_u16(bytes, 54)?);
        let program_header_count = usize::from(read_u16(bytes, 56)?);
        if program_header_offset < ELF_HEADER_SIZE
            || program_header_size != PROGRAM_HEADER_SIZE
            || program_header_count == 0
        {
            return Err(Error::MalformedProgramHeaders);
        }
        if program_header_count > MAX_PROGRAM_HEADERS {
            return Err(Error::TooManyProgramHeaders);
        }
        let program_header_bytes = program_header_count
            .checked_mul(program_header_size)
            .ok_or(Error::MalformedProgramHeaders)?;
        let program_header_end = program_header_offset
            .checked_add(program_header_bytes)
            .filter(|end| *end <= bytes.len())
            .ok_or(Error::MalformedProgramHeaders)?;

        let mut image = Self {
            bytes,
            entry,
            position_independent: elf_type == ET_DYN,
            shared_object,
            load_bias: 0,
            rela_file_offset: 0,
            rela_count: 0,
            dynamic: None,
            image_page_count: 0,
            segments: [LoadSegment::EMPTY; MAX_LOAD_SEGMENTS],
            segment_count: 0,
        };
        let mut image_page_count = 0u64;
        let mut entry_is_executable = false;
        let mut dynamic_section = None;

        for header_offset in
            (program_header_offset..program_header_end).step_by(program_header_size)
        {
            let kind = read_u32(bytes, header_offset)?;
            let flags = read_u32(bytes, header_offset + 4)?;
            if kind == PT_DYNAMIC {
                if elf_type != ET_DYN {
                    return Err(Error::UnsupportedDynamicFeatures);
                }
                if dynamic_section.is_some() {
                    return Err(Error::InvalidDynamicSection);
                }
                dynamic_section = Some((
                    usize::try_from(read_u64(bytes, header_offset + 8)?)
                        .map_err(|_| Error::InvalidDynamicSection)?,
                    read_u64(bytes, header_offset + 16)?,
                    usize::try_from(read_u64(bytes, header_offset + 32)?)
                        .map_err(|_| Error::InvalidDynamicSection)?,
                    read_u64(bytes, header_offset + 40)?,
                ));
                continue;
            }
            if kind == PT_GNU_STACK {
                if flags & PF_X != 0 {
                    return Err(Error::ExecutableStack);
                }
                continue;
            }
            if matches!(kind, PT_INTERP | PT_TLS) {
                return Err(Error::UnsupportedDynamicFeatures);
            }
            if kind != PT_LOAD {
                continue;
            }
            if image.segment_count == MAX_LOAD_SEGMENTS {
                return Err(Error::TooManyLoadSegments);
            }

            let file_offset = usize::try_from(read_u64(bytes, header_offset + 8)?)
                .map_err(|_| Error::InvalidLoadSegment)?;
            let virtual_address = read_u64(bytes, header_offset + 16)?;
            let file_size = usize::try_from(read_u64(bytes, header_offset + 32)?)
                .map_err(|_| Error::InvalidLoadSegment)?;
            let memory_size = read_u64(bytes, header_offset + 40)?;
            let alignment = read_u64(bytes, header_offset + 48)?;
            if memory_size == 0
                || file_size as u64 > memory_size
                || flags & PF_R == 0
                || flags & !(PF_R | PF_W | PF_X) != 0
            {
                return Err(Error::InvalidLoadSegment);
            }
            if flags & PF_W != 0 && flags & PF_X != 0 {
                return Err(Error::WritableExecutableSegment);
            }
            if alignment > 1
                && (!alignment.is_power_of_two()
                    || virtual_address % alignment != file_offset as u64 % alignment)
            {
                return Err(Error::InvalidLoadSegment);
            }

            let _file_end = file_offset
                .checked_add(file_size)
                .filter(|end| *end <= bytes.len())
                .ok_or(Error::InvalidLoadSegment)?;
            let memory_end = virtual_address
                .checked_add(memory_size)
                .filter(|end| *end <= USER_ADDRESS_LIMIT)
                .ok_or(Error::InvalidLoadSegment)?;
            let page_start = virtual_address & !(PAGE_SIZE - 1);
            let page_end = align_up_page(memory_end).ok_or(Error::InvalidLoadSegment)?;
            if (elf_type == ET_EXEC && page_start < PAGE_SIZE)
                || page_end > USER_ADDRESS_LIMIT
                || page_start >= page_end
            {
                return Err(Error::InvalidLoadSegment);
            }

            for existing in &image.segments[..image.segment_count] {
                if page_start < existing.page_end && existing.page_start < page_end {
                    return Err(Error::OverlappingSegments);
                }
            }
            let page_count = (page_end - page_start) / PAGE_SIZE;
            image_page_count = image_page_count
                .checked_add(page_count)
                .filter(|count| *count <= MAX_IMAGE_PAGES)
                .ok_or(Error::TooManyImagePages)?;

            let file_end_virtual = virtual_address
                .checked_add(file_size as u64)
                .ok_or(Error::InvalidLoadSegment)?;
            if !shared_object
                && flags & PF_X != 0
                && entry >= virtual_address
                && entry < file_end_virtual
            {
                entry_is_executable = true;
            }
            image.segments[image.segment_count] = LoadSegment {
                file_offset,
                virtual_address,
                file_size,
                memory_size,
                page_start,
                page_end,
                flags,
            };
            image.segment_count += 1;
        }

        if image.segment_count == 0 {
            return Err(Error::InvalidLoadSegment);
        }
        if !shared_object && !entry_is_executable {
            return Err(Error::EntryNotExecutable);
        }
        image.image_page_count = image_page_count;

        match (elf_type, dynamic_section) {
            (ET_EXEC, None) if !shared_object => {}
            (ET_EXEC, Some(_)) | (ET_DYN, None) => {
                return Err(Error::UnsupportedDynamicFeatures);
            }
            (ET_DYN, Some((file_offset, virtual_address, file_size, memory_size))) => {
                let min_page = image.segments[..image.segment_count]
                    .iter()
                    .map(|segment| segment.page_start)
                    .min()
                    .ok_or(Error::InvalidLoadSegment)?;
                image.load_bias = load_base
                    .checked_sub(min_page)
                    .ok_or(Error::InvalidLoadSegment)?;
                let max_page = image.segments[..image.segment_count]
                    .iter()
                    .map(|segment| segment.page_end)
                    .max()
                    .ok_or(Error::InvalidLoadSegment)?;
                if max_page
                    .checked_sub(min_page)
                    .filter(|span| *span <= MAX_IMAGE_PAGES * PAGE_SIZE)
                    .is_none()
                {
                    return Err(Error::TooManyImagePages);
                }
                for segment in &mut image.segments[..image.segment_count] {
                    segment.page_start = segment
                        .page_start
                        .checked_add(image.load_bias)
                        .ok_or(Error::InvalidLoadSegment)?;
                    segment.page_end = segment
                        .page_end
                        .checked_add(image.load_bias)
                        .filter(|end| *end <= USER_ADDRESS_LIMIT)
                        .ok_or(Error::InvalidLoadSegment)?;
                }
                image.entry = if shared_object {
                    0
                } else {
                    entry
                        .checked_add(image.load_bias)
                        .filter(|entry| *entry < USER_ADDRESS_LIMIT)
                        .ok_or(Error::InvalidLoadSegment)?
                };

                let dynamic_end = file_offset
                    .checked_add(file_size)
                    .filter(|end| *end <= bytes.len())
                    .ok_or(Error::InvalidDynamicSection)?;
                if file_size == 0
                    || file_size % 16 != 0
                    || memory_size < file_size as u64
                    || image.file_offset_for_virtual(virtual_address, file_size)? != file_offset
                {
                    return Err(Error::InvalidDynamicSection);
                }
                let tags = parse_dynamic_entries(bytes, file_offset, dynamic_end)?;
                match (tags.rela_address, tags.rela_size, tags.rela_entry_size) {
                    (None, None, None) => {}
                    (Some(_), Some(0), Some(RELA_ENTRY_SIZE)) => {}
                    (Some(address), Some(size), Some(RELA_ENTRY_SIZE))
                        if size % RELA_ENTRY_SIZE == 0
                            && size / RELA_ENTRY_SIZE <= MAX_RELOCATIONS =>
                    {
                        image.rela_file_offset = image.file_offset_for_virtual(address, size)?;
                        image.rela_count = size / RELA_ENTRY_SIZE;
                    }
                    _ => return Err(Error::InvalidDynamicSection),
                }
                if tags
                    .rela_count
                    .is_some_and(|count| count != image.rela_count)
                {
                    return Err(Error::InvalidDynamicSection);
                }
                let dynamic = image.build_dynamic_info(tags)?;
                if shared_object {
                    if dynamic.needed_name_offset.is_some()
                        || dynamic.soname_offset.is_none()
                        || dynamic.symbol_count == 0
                    {
                        return Err(Error::InvalidSharedObject);
                    }
                } else if dynamic.soname_offset.is_some() {
                    return Err(Error::InvalidDynamicSection);
                }
                image.dynamic = Some(dynamic);
                image.validate_relocations()?;
            }
            _ => return Err(Error::UnsupportedElf),
        }
        Ok(image)
    }
}

fn align_up_page(address: u64) -> Option<u64> {
    address
        .checked_add(PAGE_SIZE - 1)
        .map(|address| address & !(PAGE_SIZE - 1))
}

pub(super) fn read_u16(bytes: &[u8], offset: usize) -> Result<u16, Error> {
    let field = bytes
        .get(offset..offset.checked_add(2).ok_or(Error::InvalidHeader)?)
        .ok_or(Error::InvalidHeader)?;
    Ok(u16::from_le_bytes([field[0], field[1]]))
}

pub(super) fn read_u32(bytes: &[u8], offset: usize) -> Result<u32, Error> {
    let field = bytes
        .get(offset..offset.checked_add(4).ok_or(Error::InvalidHeader)?)
        .ok_or(Error::InvalidHeader)?;
    Ok(u32::from_le_bytes([field[0], field[1], field[2], field[3]]))
}

pub(super) fn read_u64(bytes: &[u8], offset: usize) -> Result<u64, Error> {
    let field = bytes
        .get(offset..offset.checked_add(8).ok_or(Error::InvalidHeader)?)
        .ok_or(Error::InvalidHeader)?;
    Ok(u64::from_le_bytes([
        field[0], field[1], field[2], field[3], field[4], field[5], field[6], field[7],
    ]))
}
