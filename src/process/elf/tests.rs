use super::{ElfImage, Error, PIE_LOAD_BASE, SHARED_LOAD_BASE, STT_FUNC, validate_library_name};
use std::{vec, vec::Vec};

fn minimal_elf(flags: u32) -> Vec<u8> {
    let mut bytes = vec![0; 124];
    bytes[..7].copy_from_slice(b"\x7FELF\x02\x01\x01");
    put_u16(&mut bytes, 16, 2);
    put_u16(&mut bytes, 18, 62);
    put_u32(&mut bytes, 20, 1);
    put_u64(&mut bytes, 24, 0x0040_0000);
    put_u64(&mut bytes, 32, 64);
    put_u16(&mut bytes, 52, 64);
    put_u16(&mut bytes, 54, 56);
    put_u16(&mut bytes, 56, 1);
    put_u32(&mut bytes, 64, 1);
    put_u32(&mut bytes, 68, flags);
    put_u64(&mut bytes, 72, 120);
    put_u64(&mut bytes, 80, 0x0040_0000);
    put_u64(&mut bytes, 96, 4);
    put_u64(&mut bytes, 104, 0x1000);
    put_u64(&mut bytes, 112, 1);
    bytes[120..124].copy_from_slice(&[0x90, 0x90, 0x90, 0xC3]);
    bytes
}

fn minimal_pie() -> Vec<u8> {
    let mut bytes = vec![0; 0x3000];
    bytes[..7].copy_from_slice(b"\x7FELF\x02\x01\x01");
    put_u16(&mut bytes, 16, 3);
    put_u16(&mut bytes, 18, 62);
    put_u32(&mut bytes, 20, 1);
    put_u64(&mut bytes, 24, 0x200);
    put_u64(&mut bytes, 32, 64);
    put_u16(&mut bytes, 52, 64);
    put_u16(&mut bytes, 54, 56);
    put_u16(&mut bytes, 56, 3);
    put_program_header(&mut bytes, 64, 1, 5, 0, 0, 0x1000, 0x1000, 0x1000);
    put_program_header(
        &mut bytes, 120, 1, 6, 0x1000, 0x1000, 0x2000, 0x3000, 0x1000,
    );
    put_program_header(&mut bytes, 176, 2, 6, 0x1100, 0x1100, 64, 64, 8);
    bytes[0x200..0x204].copy_from_slice(&[0x90, 0x90, 0x90, 0xC3]);
    put_u64(&mut bytes, 0x1100, 7);
    put_u64(&mut bytes, 0x1108, 0x1200);
    put_u64(&mut bytes, 0x1110, 8);
    put_u64(&mut bytes, 0x1118, 24);
    put_u64(&mut bytes, 0x1120, 9);
    put_u64(&mut bytes, 0x1128, 24);
    put_u64(&mut bytes, 0x1130, 0);
    put_u64(&mut bytes, 0x1200, 0x1300);
    put_u64(&mut bytes, 0x1208, 8);
    put_u64(&mut bytes, 0x1210, 0x2345);
    bytes
}

fn minimal_dynamic_image(shared_object: bool) -> Vec<u8> {
    let mut bytes = vec![0; 0x2000];
    bytes[..7].copy_from_slice(b"\x7FELF\x02\x01\x01");
    put_u16(&mut bytes, 16, 3);
    put_u16(&mut bytes, 18, 62);
    put_u32(&mut bytes, 20, 1);
    put_u64(&mut bytes, 24, if shared_object { 0 } else { 0x200 });
    put_u64(&mut bytes, 32, 64);
    put_u16(&mut bytes, 52, 64);
    put_u16(&mut bytes, 54, 56);
    put_u16(&mut bytes, 56, 3);
    put_program_header(&mut bytes, 64, 1, 5, 0, 0, 0x1000, 0x1000, 0x1000);
    put_program_header(
        &mut bytes, 120, 1, 6, 0x1000, 0x1000, 0x1000, 0x2000, 0x1000,
    );

    let mut dynamic_entries = vec![
        (4, 0x1400),
        (5, 0x1300),
        (6, 0x1320),
        (7, 0x1200),
        (8, 24),
        (9, 24),
        (10, 22),
        (11, 24),
        (0x6FFF_FFF9, 1),
    ];
    if shared_object {
        dynamic_entries.insert(0, (14, 10));
    } else {
        dynamic_entries.insert(0, (1, 10));
        dynamic_entries.push((0x6FFF_FFFB, 0x0800_0001));
        dynamic_entries.push((21, 0));
    }
    dynamic_entries.push((0, 0));
    let dynamic_size = dynamic_entries.len() * 16;
    put_program_header(
        &mut bytes,
        176,
        2,
        6,
        0x1100,
        0x1100,
        dynamic_size as u64,
        dynamic_size as u64,
        8,
    );
    for (index, (tag, value)) in dynamic_entries.iter().enumerate() {
        put_u64(&mut bytes, 0x1100 + index * 16, *tag);
        put_u64(&mut bytes, 0x1108 + index * 16, *value);
    }

    let strings = b"\0probe_fn\0libprobe.so\0";
    bytes[0x1300..0x1300 + strings.len()].copy_from_slice(strings);
    put_u32(&mut bytes, 0x1400, 1);
    put_u32(&mut bytes, 0x1404, 2);
    put_u32(&mut bytes, 0x1408, 1);
    put_u32(&mut bytes, 0x140C, 0);
    put_u32(&mut bytes, 0x1410, 0);

    put_u32(&mut bytes, 0x1320 + 24, 1);
    bytes[0x1320 + 24 + 4] = 0x12;
    put_u16(
        &mut bytes,
        0x1320 + 24 + 6,
        if shared_object { 1 } else { 0 },
    );
    put_u64(
        &mut bytes,
        0x1320 + 24 + 8,
        if shared_object { 0x300 } else { 0 },
    );
    put_u64(
        &mut bytes,
        0x1320 + 24 + 16,
        if shared_object { 1 } else { 0 },
    );
    put_u64(&mut bytes, 0x1200, 0x1500);
    put_u64(
        &mut bytes,
        0x1208,
        if shared_object { 8 } else { (1 << 32) | 6 },
    );
    put_u64(&mut bytes, 0x1210, if shared_object { 0x350 } else { 0 });
    bytes[0x200..0x204].copy_from_slice(&[0x90, 0x90, 0x90, 0xC3]);
    bytes
}

fn put_program_header(
    bytes: &mut [u8],
    offset: usize,
    kind: u32,
    flags: u32,
    file_offset: u64,
    virtual_address: u64,
    file_size: u64,
    memory_size: u64,
    alignment: u64,
) {
    put_u32(bytes, offset, kind);
    put_u32(bytes, offset + 4, flags);
    put_u64(bytes, offset + 8, file_offset);
    put_u64(bytes, offset + 16, virtual_address);
    put_u64(bytes, offset + 32, file_size);
    put_u64(bytes, offset + 40, memory_size);
    put_u64(bytes, offset + 48, alignment);
}

fn put_u16(bytes: &mut [u8], offset: usize, value: u16) {
    bytes[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
}

fn put_u32(bytes: &mut [u8], offset: usize, value: u32) {
    bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}

fn put_u64(bytes: &mut [u8], offset: usize, value: u64) {
    bytes[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
}

#[test]
fn accepts_static_x86_64_rx_load_segment() {
    let bytes = minimal_elf(5);
    let image = ElfImage::parse(&bytes).unwrap();
    assert_eq!(image.entry(), 0x0040_0000);
    assert!(!image.is_position_independent());
}

#[test]
fn accepts_pie_with_bounded_relative_relocations() {
    let bytes = minimal_pie();
    let image = ElfImage::parse(&bytes).unwrap();
    assert!(image.is_position_independent());
    assert_eq!(image.entry(), PIE_LOAD_BASE + 0x200);
    assert_eq!(image.rela_count, 1);
}

#[test]
fn accepts_one_symbol_resolved_dynamic_dependency() {
    let executable_bytes = minimal_dynamic_image(false);
    let library_bytes = minimal_dynamic_image(true);
    let executable = ElfImage::parse(&executable_bytes).unwrap();
    let library = ElfImage::parse_shared_object(&library_bytes).unwrap();
    assert_eq!(
        executable.needed_library_name(),
        Ok(Some(&b"libprobe.so"[..]))
    );
    assert_eq!(library.soname(), Ok(Some(&b"libprobe.so"[..])));
    assert_eq!(
        library.resolve_symbol(b"probe_fn", STT_FUNC),
        Ok(SHARED_LOAD_BASE + 0x300)
    );
    assert_eq!(
        library.resolve_symbol(b"missing_fn", STT_FUNC),
        Err(Error::UnresolvedSymbol)
    );
}

#[test]
fn rejects_invalid_shared_object_names_and_hash_chains() {
    for name in [&b"libprobe.so"[..], &b"lib-probe_1.so"[..]] {
        assert_eq!(validate_library_name(name), Ok(()));
    }
    for name in [
        &b"../libprobe.so"[..],
        &b"lib../probe.so"[..],
        &b"probe.so"[..],
        &b"libprobe.dll"[..],
    ] {
        assert_eq!(
            validate_library_name(name),
            Err(Error::InvalidDependencyName)
        );
    }

    let mut malformed = minimal_dynamic_image(true);
    put_u32(&mut malformed, 0x1410, 2);
    assert_eq!(
        ElfImage::parse_shared_object(&malformed).err(),
        Some(Error::InvalidDynamicSymbolTable)
    );
}

#[test]
fn rejects_unsupported_or_unsafe_pie_relocations() {
    let mut symbol_relocation = minimal_pie();
    put_u64(&mut symbol_relocation, 0x1208, (1 << 32) | 8);
    assert_eq!(
        ElfImage::parse(&symbol_relocation).err(),
        Some(Error::UnsupportedRelocation)
    );

    let mut text_relocation = minimal_pie();
    put_u64(&mut text_relocation, 0x1200, 0x200);
    assert_eq!(
        ElfImage::parse(&text_relocation).err(),
        Some(Error::InvalidRelocation)
    );

    let mut external_relocation_table = minimal_pie();
    put_u64(&mut external_relocation_table, 0x1108, 0x5000);
    assert_eq!(
        ElfImage::parse(&external_relocation_table).err(),
        Some(Error::InvalidDynamicSection)
    );
}

#[test]
fn rejects_writable_executable_segments_and_non_executable_entry() {
    let wx_image = minimal_elf(7);
    assert_eq!(
        ElfImage::parse(&wx_image).err(),
        Some(Error::WritableExecutableSegment)
    );

    let mut invalid_entry = minimal_elf(4);
    put_u64(&mut invalid_entry, 24, 0x0040_0001);
    assert_eq!(
        ElfImage::parse(&invalid_entry).err(),
        Some(Error::EntryNotExecutable)
    );
}

#[test]
fn rejects_out_of_bounds_and_overlapping_load_segments() {
    let mut out_of_bounds = minimal_elf(5);
    put_u64(&mut out_of_bounds, 96, 8);
    assert_eq!(
        ElfImage::parse(&out_of_bounds).err(),
        Some(Error::InvalidLoadSegment)
    );

    let mut overlapping = minimal_elf(5);
    overlapping.resize(180, 0);
    put_u16(&mut overlapping, 56, 2);
    put_u32(&mut overlapping, 120, 1);
    put_u32(&mut overlapping, 124, 4);
    put_u64(&mut overlapping, 128, 124);
    put_u64(&mut overlapping, 136, 0x0040_0004);
    put_u64(&mut overlapping, 152, 4);
    put_u64(&mut overlapping, 160, 0x1000);
    put_u64(&mut overlapping, 168, 1);
    assert_eq!(
        ElfImage::parse(&overlapping).err(),
        Some(Error::OverlappingSegments)
    );
}

#[test]
fn rejects_executable_stack_dynamic_images_and_oversized_images() {
    let mut executable_stack = minimal_elf(5);
    executable_stack.resize(176, 0);
    put_u16(&mut executable_stack, 56, 2);
    put_u32(&mut executable_stack, 120, 0x6474_E551);
    put_u32(&mut executable_stack, 124, 7);
    assert_eq!(
        ElfImage::parse(&executable_stack).err(),
        Some(Error::ExecutableStack)
    );

    let mut dynamic = minimal_elf(5);
    put_u32(&mut dynamic, 64, 2);
    assert_eq!(
        ElfImage::parse(&dynamic).err(),
        Some(Error::UnsupportedDynamicFeatures)
    );

    let mut oversized = minimal_elf(5);
    put_u64(&mut oversized, 104, 0x101_000);
    assert_eq!(
        ElfImage::parse(&oversized).err(),
        Some(Error::TooManyImagePages)
    );
}
