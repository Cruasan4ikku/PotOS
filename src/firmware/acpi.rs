use alloc::vec::Vec;

const RSDP_V1_LENGTH: usize = 20;
const RSDP_V2_MIN_LENGTH: usize = 36;
const SDT_HEADER_LENGTH: usize = 36;
const MADT_HEADER_LENGTH: usize = 44;
const MAX_ACPI_TABLE_LENGTH: usize = 64 * 1024;
const MAX_RSDP_LENGTH: usize = 4096;
const MAX_IO_APICS: usize = 4;
const MAX_INTERRUPT_OVERRIDES: usize = 16;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    AddressOverflow,
    BadChecksum,
    BadRootSignature,
    BadSignature,
    InvalidLength,
    MalformedEntry,
    MissingRootTable,
    MemoryReadFailed,
    NoMadt,
    TooManyInterruptOverrides,
    TooManyIoApics,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RootTable {
    pub address: u64,
    pub entry_width: usize,
    pub signature: [u8; 4],
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct IoApic {
    pub id: u8,
    pub physical_address: u32,
    pub global_interrupt_base: u32,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct InterruptOverride {
    pub bus: u8,
    pub source: u8,
    pub global_interrupt: u32,
    pub flags: u16,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Madt {
    pub local_apic_address: u64,
    pub legacy_pic_present: bool,
    pub io_apics: [IoApic; MAX_IO_APICS],
    pub io_apic_count: usize,
    pub overrides: [InterruptOverride; MAX_INTERRUPT_OVERRIDES],
    pub override_count: usize,
}

pub fn parse_rsdp(bytes: &[u8]) -> Result<RootTable, Error> {
    if bytes.len() < RSDP_V1_LENGTH || &bytes[..8] != b"RSD PTR " {
        return Err(Error::BadSignature);
    }
    if checksum(&bytes[..RSDP_V1_LENGTH]) != 0 {
        return Err(Error::BadChecksum);
    }

    let revision = bytes[15];
    if revision < 2 {
        let address = u64::from(read_u32(bytes, 16)?);
        if address == 0 {
            return Err(Error::MissingRootTable);
        }
        return Ok(RootTable {
            address,
            entry_width: 4,
            signature: *b"RSDT",
        });
    }

    if bytes.len() < RSDP_V2_MIN_LENGTH {
        return Err(Error::InvalidLength);
    }
    let length = read_u32(bytes, 20)? as usize;
    if !(RSDP_V2_MIN_LENGTH..=MAX_RSDP_LENGTH).contains(&length) || bytes.len() < length {
        return Err(Error::InvalidLength);
    }
    if checksum(&bytes[..length]) != 0 {
        return Err(Error::BadChecksum);
    }

    let xsdt = read_u64(bytes, 24)?;
    if xsdt != 0 {
        return Ok(RootTable {
            address: xsdt,
            entry_width: 8,
            signature: *b"XSDT",
        });
    }

    let rsdt = u64::from(read_u32(bytes, 16)?);
    if rsdt == 0 {
        return Err(Error::MissingRootTable);
    }
    Ok(RootTable {
        address: rsdt,
        entry_width: 4,
        signature: *b"RSDT",
    })
}

pub fn parse_madt(table: &[u8]) -> Result<Madt, Error> {
    validate_sdt(table, b"APIC")?;
    if table.len() < MADT_HEADER_LENGTH {
        return Err(Error::InvalidLength);
    }

    let mut madt = Madt {
        local_apic_address: u64::from(read_u32(table, SDT_HEADER_LENGTH)?),
        legacy_pic_present: read_u32(table, SDT_HEADER_LENGTH + 4)? & 1 != 0,
        io_apics: [IoApic::default(); MAX_IO_APICS],
        io_apic_count: 0,
        overrides: [InterruptOverride::default(); MAX_INTERRUPT_OVERRIDES],
        override_count: 0,
    };

    let table_length = sdt_length(table)?;
    let mut offset = MADT_HEADER_LENGTH;
    while offset < table_length {
        if table_length - offset < 2 {
            return Err(Error::MalformedEntry);
        }
        let entry_type = table[offset];
        let entry_length = usize::from(table[offset + 1]);
        if entry_length < 2 || entry_length > table_length - offset {
            return Err(Error::MalformedEntry);
        }

        match entry_type {
            1 => {
                if entry_length < 12 {
                    return Err(Error::MalformedEntry);
                }
                if madt.io_apic_count == MAX_IO_APICS {
                    return Err(Error::TooManyIoApics);
                }
                madt.io_apics[madt.io_apic_count] = IoApic {
                    id: table[offset + 2],
                    physical_address: read_u32(table, offset + 4)?,
                    global_interrupt_base: read_u32(table, offset + 8)?,
                };
                madt.io_apic_count += 1;
            }
            2 => {
                if entry_length < 10 {
                    return Err(Error::MalformedEntry);
                }
                if madt.override_count == MAX_INTERRUPT_OVERRIDES {
                    return Err(Error::TooManyInterruptOverrides);
                }
                madt.overrides[madt.override_count] = InterruptOverride {
                    bus: table[offset + 2],
                    source: table[offset + 3],
                    global_interrupt: read_u32(table, offset + 4)?,
                    flags: read_u16(table, offset + 8)?,
                };
                madt.override_count += 1;
            }
            5 => {
                if entry_length < 12 {
                    return Err(Error::MalformedEntry);
                }
                madt.local_apic_address = read_u64(table, offset + 4)?;
            }
            _ => {}
        }
        offset += entry_length;
    }

    Ok(madt)
}

pub fn discover_madt(
    rsdp_address: usize,
    hhdm_offset: u64,
    mut read_physical: impl FnMut(u64, &mut [u8]) -> Result<(), Error>,
) -> Result<Madt, Error> {
    let rsdp_physical = address_to_physical(rsdp_address as u64, hhdm_offset)?;
    let mut rsdp_v1 = [0; RSDP_V1_LENGTH];
    read_physical(rsdp_physical, &mut rsdp_v1)?;
    let revision = rsdp_v1[15];
    let rsdp = if revision < 2 {
        let mut rsdp = allocate_buffer(RSDP_V1_LENGTH)?;
        rsdp.copy_from_slice(&rsdp_v1);
        rsdp
    } else {
        let mut header = [0; RSDP_V2_MIN_LENGTH];
        read_physical(rsdp_physical, &mut header)?;
        let length = read_u32(&header, 20)? as usize;
        if !(RSDP_V2_MIN_LENGTH..=MAX_RSDP_LENGTH).contains(&length) {
            return Err(Error::InvalidLength);
        }
        let mut rsdp = allocate_buffer(length)?;
        read_physical(rsdp_physical, &mut rsdp)?;
        rsdp
    };
    let root = parse_rsdp(&rsdp)?;

    let root_table = read_sdt(root.address, &mut read_physical)?;
    validate_sdt(&root_table, &root.signature)?;
    let root_length = sdt_length(&root_table)?;
    if (root_length - SDT_HEADER_LENGTH) % root.entry_width != 0 {
        return Err(Error::InvalidLength);
    }

    for offset in (SDT_HEADER_LENGTH..root_length).step_by(root.entry_width) {
        let table_address = match root.entry_width {
            4 => u64::from(read_u32(&root_table, offset)?),
            8 => read_u64(&root_table, offset)?,
            _ => return Err(Error::InvalidLength),
        };
        if table_address == 0 {
            continue;
        }
        let table = read_sdt(table_address, &mut read_physical)?;
        if &table[..4] == b"APIC" {
            return parse_madt(&table);
        }
    }

    Err(Error::NoMadt)
}

fn read_sdt(
    physical_address: u64,
    read_physical: &mut impl FnMut(u64, &mut [u8]) -> Result<(), Error>,
) -> Result<Vec<u8>, Error> {
    let mut header = [0; SDT_HEADER_LENGTH];
    read_physical(physical_address, &mut header)?;
    let length = sdt_length(&header)?;
    let mut table = allocate_buffer(length)?;
    read_physical(physical_address, &mut table)?;
    let signature: [u8; 4] = header[..4].try_into().map_err(|_| Error::InvalidLength)?;
    validate_sdt(&table, &signature)?;
    Ok(table)
}

fn allocate_buffer(length: usize) -> Result<Vec<u8>, Error> {
    let mut buffer = Vec::new();
    buffer
        .try_reserve_exact(length)
        .map_err(|_| Error::MemoryReadFailed)?;
    buffer.resize(length, 0);
    Ok(buffer)
}

fn address_to_physical(address: u64, hhdm_offset: u64) -> Result<u64, Error> {
    if address >= hhdm_offset && is_canonical(address) {
        return address
            .checked_sub(hhdm_offset)
            .ok_or(Error::AddressOverflow);
    }
    Ok(address)
}

fn validate_sdt(table: &[u8], signature: &[u8; 4]) -> Result<(), Error> {
    if table.len() < SDT_HEADER_LENGTH {
        return Err(Error::InvalidLength);
    }
    if &table[..4] != signature {
        return Err(Error::BadSignature);
    }
    let length = sdt_length(table)?;
    if table.len() < length {
        return Err(Error::InvalidLength);
    }
    if checksum(&table[..length]) != 0 {
        return Err(Error::BadChecksum);
    }
    Ok(())
}

fn sdt_length(header: &[u8]) -> Result<usize, Error> {
    if header.len() < SDT_HEADER_LENGTH {
        return Err(Error::InvalidLength);
    }
    let length = read_u32(header, 4)? as usize;
    if !(SDT_HEADER_LENGTH..=MAX_ACPI_TABLE_LENGTH).contains(&length) {
        return Err(Error::InvalidLength);
    }
    Ok(length)
}

fn checksum(bytes: &[u8]) -> u8 {
    bytes.iter().fold(0u8, |sum, byte| sum.wrapping_add(*byte))
}

fn is_canonical(address: u64) -> bool {
    let sign_extended = address >> 47;
    sign_extended == 0 || sign_extended == 0x1_FFFF
}

fn read_u16(bytes: &[u8], offset: usize) -> Result<u16, Error> {
    let value = bytes.get(offset..offset + 2).ok_or(Error::InvalidLength)?;
    Ok(u16::from_le_bytes([value[0], value[1]]))
}

fn read_u32(bytes: &[u8], offset: usize) -> Result<u32, Error> {
    let value = bytes.get(offset..offset + 4).ok_or(Error::InvalidLength)?;
    Ok(u32::from_le_bytes([value[0], value[1], value[2], value[3]]))
}

fn read_u64(bytes: &[u8], offset: usize) -> Result<u64, Error> {
    let value = bytes.get(offset..offset + 8).ok_or(Error::InvalidLength)?;
    Ok(u64::from_le_bytes([
        value[0], value[1], value[2], value[3], value[4], value[5], value[6], value[7],
    ]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{vec, vec::Vec};

    fn finalize_checksum(bytes: &mut [u8], offset: usize) {
        bytes[offset] = 0;
        bytes[offset] = 0u8.wrapping_sub(checksum(bytes));
    }

    fn madt_with(entries: &[u8]) -> Vec<u8> {
        let mut table = vec![0; MADT_HEADER_LENGTH];
        table[..4].copy_from_slice(b"APIC");
        table[SDT_HEADER_LENGTH..SDT_HEADER_LENGTH + 4]
            .copy_from_slice(&0xFEE0_0000u32.to_le_bytes());
        table[SDT_HEADER_LENGTH + 4..MADT_HEADER_LENGTH].copy_from_slice(&1u32.to_le_bytes());
        table.extend_from_slice(entries);
        let length = table.len() as u32;
        table[4..8].copy_from_slice(&length.to_le_bytes());
        finalize_checksum(&mut table, 9);
        table
    }

    #[test]
    fn parses_ioapic_overrides_and_local_apic_address_override() {
        let mut entries = vec![1, 12, 2, 0];
        entries.extend_from_slice(&0xFEC0_0000u32.to_le_bytes());
        entries.extend_from_slice(&0u32.to_le_bytes());
        entries.extend_from_slice(&[2, 10, 0, 0]);
        entries.extend_from_slice(&2u32.to_le_bytes());
        entries.extend_from_slice(&0x000D_u16.to_le_bytes());
        entries.extend_from_slice(&[5, 12, 0, 0]);
        entries.extend_from_slice(&0xFEE0_1000u64.to_le_bytes());
        let table = madt_with(&entries);

        let madt = parse_madt(&table).unwrap();
        assert_eq!(madt.local_apic_address, 0xFEE0_1000);
        assert!(madt.legacy_pic_present);
        assert_eq!(madt.io_apic_count, 1);
        assert_eq!(madt.io_apics[0].physical_address, 0xFEC0_0000);
        assert_eq!(madt.overrides[0].global_interrupt, 2);
        assert_eq!(madt.overrides[0].flags, 0x000D);
    }

    #[test]
    fn rejects_bad_madt_checksum_and_entry_bounds() {
        let mut table = madt_with(&[]);
        table[10] ^= 1;
        assert_eq!(parse_madt(&table), Err(Error::BadChecksum));

        let table = madt_with(&[1, 12, 0]);
        assert_eq!(parse_madt(&table), Err(Error::MalformedEntry));
    }

    #[test]
    fn parses_extended_rsdp_and_prefers_xsdt() {
        let mut rsdp = vec![0; RSDP_V2_MIN_LENGTH];
        rsdp[..8].copy_from_slice(b"RSD PTR ");
        rsdp[15] = 2;
        rsdp[20..24].copy_from_slice(&(RSDP_V2_MIN_LENGTH as u32).to_le_bytes());
        rsdp[24..32].copy_from_slice(&0x1234_5678u64.to_le_bytes());
        finalize_checksum(&mut rsdp[..RSDP_V1_LENGTH], 8);
        finalize_checksum(&mut rsdp, 32);

        assert_eq!(
            parse_rsdp(&rsdp),
            Ok(RootTable {
                address: 0x1234_5678,
                entry_width: 8,
                signature: *b"XSDT",
            })
        );
    }

    #[test]
    fn discovers_madt_through_physical_memory_reader() {
        let mut rsdp = vec![0; RSDP_V2_MIN_LENGTH];
        rsdp[..8].copy_from_slice(b"RSD PTR ");
        rsdp[15] = 2;
        rsdp[20..24].copy_from_slice(&(RSDP_V2_MIN_LENGTH as u32).to_le_bytes());
        rsdp[24..32].copy_from_slice(&0x2000u64.to_le_bytes());
        finalize_checksum(&mut rsdp[..RSDP_V1_LENGTH], 8);
        finalize_checksum(&mut rsdp, 32);

        let mut xsdt = vec![0; SDT_HEADER_LENGTH + 8];
        xsdt[..4].copy_from_slice(b"XSDT");
        let xsdt_length = xsdt.len() as u32;
        xsdt[4..8].copy_from_slice(&xsdt_length.to_le_bytes());
        xsdt[SDT_HEADER_LENGTH..].copy_from_slice(&0x3000u64.to_le_bytes());
        finalize_checksum(&mut xsdt, 9);

        let madt = madt_with(&[]);
        let mut physical_memory = vec![0; 0x4000];
        physical_memory[0x1000..0x1000 + rsdp.len()].copy_from_slice(&rsdp);
        physical_memory[0x2000..0x2000 + xsdt.len()].copy_from_slice(&xsdt);
        physical_memory[0x3000..0x3000 + madt.len()].copy_from_slice(&madt);

        let mut read_physical = |address: u64, output: &mut [u8]| {
            let start = usize::try_from(address).map_err(|_| Error::MemoryReadFailed)?;
            let end = start
                .checked_add(output.len())
                .ok_or(Error::MemoryReadFailed)?;
            let source = physical_memory
                .get(start..end)
                .ok_or(Error::MemoryReadFailed)?;
            output.copy_from_slice(source);
            Ok(())
        };
        let discovered = discover_madt(0x1000, 0xFFFF_8000_0000_0000, &mut read_physical).unwrap();
        assert_eq!(discovered.local_apic_address, 0xFEE0_0000);
    }
}
