#[path = "elf/dynamic.rs"]
mod dynamic;
#[path = "elf/load.rs"]
mod load;
#[path = "elf/parse.rs"]
mod parse;

#[cfg(test)]
#[path = "elf/tests.rs"]
mod tests;

pub use dynamic::validate_library_name;

use crate::address_space::Error as AddressSpaceError;
const ELF_HEADER_SIZE: usize = 64;
const PROGRAM_HEADER_SIZE: usize = 56;
const MAX_PROGRAM_HEADERS: usize = 32;
const MAX_LOAD_SEGMENTS: usize = 16;
const MAX_IMAGE_PAGES: u64 = 256;
pub const MAX_PROCESS_IMAGE_PAGES: u64 = MAX_IMAGE_PAGES * 2;
const MAX_RELOCATIONS: usize = 1024;
const MAX_DYNAMIC_SYMBOLS: usize = 1024;
const MAX_DYNAMIC_STRINGS: usize = 4096;
const MAX_DYNAMIC_ENTRIES: usize = 128;
const USER_ADDRESS_LIMIT: u64 = 0x0000_8000_0000_0000;
const PIE_LOAD_BASE: u64 = 0x0000_0000_4000_0000;
const SHARED_LOAD_BASE: u64 = 0x0000_0000_4010_0000;
const PT_LOAD: u32 = 1;
const PT_DYNAMIC: u32 = 2;
const PT_INTERP: u32 = 3;
const PT_TLS: u32 = 7;
const PT_GNU_STACK: u32 = 0x6474_E551;
const PF_X: u32 = 1;
const PF_W: u32 = 2;
const PF_R: u32 = 4;
const ET_EXEC: u16 = 2;
const ET_DYN: u16 = 3;
const DT_NULL: i64 = 0;
const DT_NEEDED: i64 = 1;
const DT_RELA: i64 = 7;
const DT_RELASZ: i64 = 8;
const DT_RELAENT: i64 = 9;
const DT_SONAME: i64 = 14;
const DT_HASH: i64 = 4;
const DT_STRTAB: i64 = 5;
const DT_SYMTAB: i64 = 6;
const DT_STRSZ: i64 = 10;
const DT_SYMENT: i64 = 11;
const DT_DEBUG: i64 = 21;
const DT_RELACOUNT: i64 = 0x6FFF_FFF9;
const DT_FLAGS_1: i64 = 0x6FFF_FFFB;
const DT_FLAGS: i64 = 30;
const DT_GNU_HASH: i64 = 0x6FFF_FEF5;
const DF_1_PIE: u64 = 0x0800_0000;
const DF_1_NOW: u64 = 1;
const DF_TEXTREL: u64 = 4;
const R_X86_64_RELATIVE: u32 = 8;
const R_X86_64_GLOB_DAT: u32 = 6;
const RELA_ENTRY_SIZE: usize = 24;
const DYNAMIC_ENTRY_SIZE: usize = 16;
const SYMBOL_ENTRY_SIZE: usize = 24;
const SHN_UNDEF: u16 = 0;
const STB_GLOBAL: u8 = 1;
const STT_OBJECT: u8 = 1;
const STT_FUNC: u8 = 2;
const STV_DEFAULT: u8 = 0;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    InvalidHeader,
    UnsupportedElf,
    UnsupportedDynamicFeatures,
    UnsupportedRelocation,
    InvalidDynamicSection,
    InvalidDynamicSymbolTable,
    InvalidDependencyName,
    TooManyDependencies,
    InvalidSharedObject,
    UnsupportedDynamicSymbol,
    UnresolvedSymbol,
    InvalidRelocation,
    MalformedProgramHeaders,
    TooManyProgramHeaders,
    TooManyLoadSegments,
    TooManyImagePages,
    InvalidLoadSegment,
    WritableExecutableSegment,
    ExecutableStack,
    OverlappingSegments,
    EntryNotExecutable,
    AddressSpace(AddressSpaceError),
}

#[derive(Clone, Copy)]
struct LoadSegment {
    file_offset: usize,
    virtual_address: u64,
    file_size: usize,
    memory_size: u64,
    page_start: u64,
    page_end: u64,
    flags: u32,
}

impl LoadSegment {
    const EMPTY: Self = Self {
        file_offset: 0,
        virtual_address: 0,
        file_size: 0,
        memory_size: 0,
        page_start: 0,
        page_end: 0,
        flags: 0,
    };
}

pub struct ElfImage<'file> {
    bytes: &'file [u8],
    entry: u64,
    position_independent: bool,
    shared_object: bool,
    load_bias: u64,
    rela_file_offset: usize,
    rela_count: usize,
    dynamic: Option<DynamicInfo>,
    image_page_count: u64,
    segments: [LoadSegment; MAX_LOAD_SEGMENTS],
    segment_count: usize,
}

#[derive(Clone, Copy)]
struct DynamicInfo {
    string_table_file_offset: usize,
    string_table_size: usize,
    symbol_table_file_offset: usize,
    symbol_count: usize,
    hash_table_file_offset: usize,
    hash_bucket_count: usize,
    needed_name_offset: Option<usize>,
    soname_offset: Option<usize>,
}

#[derive(Clone, Copy)]
struct DynamicTags {
    rela_address: Option<u64>,
    rela_size: Option<usize>,
    rela_entry_size: Option<usize>,
    rela_count: Option<usize>,
    hash_address: Option<u64>,
    string_table_address: Option<u64>,
    string_table_size: Option<usize>,
    symbol_table_address: Option<u64>,
    symbol_entry_size: Option<usize>,
    needed_name_offset: Option<usize>,
    soname_offset: Option<usize>,
}

impl DynamicTags {
    const EMPTY: Self = Self {
        rela_address: None,
        rela_size: None,
        rela_entry_size: None,
        rela_count: None,
        hash_address: None,
        string_table_address: None,
        string_table_size: None,
        symbol_table_address: None,
        symbol_entry_size: None,
        needed_name_offset: None,
        soname_offset: None,
    };
}
