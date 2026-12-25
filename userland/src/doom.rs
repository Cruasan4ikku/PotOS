use crate::syscall::{File, FileError, Input, Surface, clock_ticks, graphics_info, sleep_ticks};
use os_abi::{GraphicsInfo, InputEvent};

const WAD_HEADER_LENGTH: usize = 12;
const WAD_DIRECTORY_ENTRY_LENGTH: usize = 16;
const XRGB8888_FORMAT: u32 = 1;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WadError {
    File(FileError),
    InvalidHeader,
    InvalidDirectory,
    InvalidLump,
    InvalidRange,
    Truncated,
}

pub struct WadFile {
    file: File,
    file_length: u64,
    directory_offset: u32,
    lump_count: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WadLump {
    name: [u8; 8],
    offset: u32,
    size: u32,
}

pub struct DoomPlatform {
    input: Input,
    surface: Surface,
    width: u32,
    height: u32,
    screen_x: u32,
    screen_y: u32,
}

impl WadLump {
    pub fn name(&self) -> &[u8; 8] {
        &self.name
    }

    pub fn size(&self) -> u32 {
        self.size
    }
}

impl DoomPlatform {
    pub fn open(width: u32, height: u32) -> Result<Self, FileError> {
        if width == 0 || height == 0 {
            return Err(FileError::InvalidArgument);
        }
        let info = graphics_info()?;
        if info.format != XRGB8888_FORMAT {
            return Err(FileError::NoDevice);
        }
        if width > info.width || height > info.height {
            return Err(FileError::InvalidArgument);
        }

        let surface = Surface::create(width, height)?;
        let input = match Input::open() {
            Ok(input) => input,
            Err(error) => {
                surface.close()?;
                return Err(error);
            }
        };
        Ok(Self {
            input,
            surface,
            width,
            height,
            screen_x: (info.width - width) / 2,
            screen_y: (info.height - height) / 2,
        })
    }

    pub fn poll_event(&mut self) -> Result<Option<InputEvent>, FileError> {
        self.input.try_read_event()
    }

    pub fn present_frame(&mut self, pixels: &[u32]) -> Result<(), FileError> {
        let pixel_count = (self.width as usize)
            .checked_mul(self.height as usize)
            .ok_or(FileError::TooLarge)?;
        if pixels.len() != pixel_count {
            return Err(FileError::InvalidArgument);
        }
        let expected_bytes = pixel_count
            .checked_mul(core::mem::size_of::<u32>())
            .ok_or(FileError::TooLarge)?;
        if self.surface.upload(pixels)? != expected_bytes {
            return Err(FileError::Io);
        }
        self.surface.present(self.screen_x, self.screen_y)
    }

    pub fn present_paletted_frame(
        &mut self,
        indices: &[u8],
        palette: &[u32],
    ) -> Result<(), FileError> {
        let pixel_count = (self.width as usize)
            .checked_mul(self.height as usize)
            .ok_or(FileError::TooLarge)?;
        if indices.len() != pixel_count || palette.len() != 256 {
            return Err(FileError::InvalidArgument);
        }
        if self.surface.upload_indexed(indices, palette)? != pixel_count {
            return Err(FileError::Io);
        }
        self.surface.present(self.screen_x, self.screen_y)
    }

    pub fn graphics_info() -> Result<GraphicsInfo, FileError> {
        graphics_info()
    }

    pub fn clock_ticks() -> Result<u64, FileError> {
        clock_ticks()
    }

    pub fn sleep_ticks(ticks: u64) -> Result<(), FileError> {
        sleep_ticks(ticks)
    }

    pub fn close(self) -> Result<(), FileError> {
        let Self { input, surface, .. } = self;
        let input_result = input.close();
        let surface_result = surface.close();
        input_result?;
        surface_result
    }
}

impl WadFile {
    pub fn open(path: &str) -> Result<Self, WadError> {
        let mut file = File::open(path).map_err(WadError::File)?;
        let result = Self::read_directory(&mut file);
        let (file_length, directory_offset, lump_count) = match result {
            Ok(directory) => directory,
            Err(error) => {
                return match file.close() {
                    Ok(()) => Err(error),
                    Err(close_error) => Err(WadError::File(close_error)),
                };
            }
        };
        Ok(Self {
            file,
            file_length,
            directory_offset,
            lump_count,
        })
    }

    fn read_directory(file: &mut File) -> Result<(u64, u32, u32), WadError> {
        let file_length = file.size().map_err(WadError::File)?;
        let mut header = [0; WAD_HEADER_LENGTH];
        read_exact(file, &mut header)?;
        if &header[..4] != b"IWAD" && &header[..4] != b"PWAD" {
            return Err(WadError::InvalidHeader);
        }

        let lump_count = u32::from_le_bytes([header[4], header[5], header[6], header[7]]);
        let directory_offset = u32::from_le_bytes([header[8], header[9], header[10], header[11]]);
        let directory_length = lump_count
            .checked_mul(WAD_DIRECTORY_ENTRY_LENGTH as u32)
            .ok_or(WadError::InvalidDirectory)?;
        let directory_end = directory_offset
            .checked_add(directory_length)
            .ok_or(WadError::InvalidDirectory)?;
        if lump_count == 0 || directory_offset < WAD_HEADER_LENGTH as u32 {
            return Err(WadError::InvalidDirectory);
        }
        if u64::from(directory_end) > file_length {
            return Err(WadError::InvalidDirectory);
        }
        Ok((file_length, directory_offset, lump_count))
    }

    pub fn lump_count(&self) -> u32 {
        self.lump_count
    }

    pub fn lump(&mut self, index: u32) -> Result<WadLump, WadError> {
        if index >= self.lump_count {
            return Err(WadError::InvalidLump);
        }
        let entry_offset = index
            .checked_mul(WAD_DIRECTORY_ENTRY_LENGTH as u32)
            .and_then(|offset| self.directory_offset.checked_add(offset))
            .ok_or(WadError::InvalidDirectory)?;
        self.file
            .seek(u64::from(entry_offset))
            .map_err(WadError::File)?;

        let mut entry = [0; WAD_DIRECTORY_ENTRY_LENGTH];
        read_exact(&mut self.file, &mut entry)?;
        let offset = u32::from_le_bytes([entry[0], entry[1], entry[2], entry[3]]);
        let size = u32::from_le_bytes([entry[4], entry[5], entry[6], entry[7]]);
        let end = offset.checked_add(size).ok_or(WadError::InvalidRange)?;
        if (size != 0 && offset < WAD_HEADER_LENGTH as u32) || u64::from(end) > self.file_length {
            return Err(WadError::InvalidRange);
        }
        let mut name = [0; 8];
        name.copy_from_slice(&entry[8..16]);
        Ok(WadLump { name, offset, size })
    }

    pub fn read_lump(
        &mut self,
        lump: &WadLump,
        offset: u32,
        output: &mut [u8],
    ) -> Result<usize, WadError> {
        if offset > lump.size {
            return Err(WadError::InvalidRange);
        }
        let lump_end = lump
            .offset
            .checked_add(lump.size)
            .ok_or(WadError::InvalidRange)?;
        if u64::from(lump_end) > self.file_length {
            return Err(WadError::InvalidRange);
        }
        let count = output.len().min((lump.size - offset) as usize);
        if count == 0 {
            return Ok(0);
        }
        let file_offset = lump
            .offset
            .checked_add(offset)
            .ok_or(WadError::InvalidRange)?;
        self.file
            .seek(u64::from(file_offset))
            .map_err(WadError::File)?;
        read_exact(&mut self.file, &mut output[..count])?;
        Ok(count)
    }

    pub fn close(self) -> Result<(), FileError> {
        self.file.close()
    }
}

fn read_exact(file: &mut File, mut output: &mut [u8]) -> Result<(), WadError> {
    while !output.is_empty() {
        let read = file.read(output).map_err(WadError::File)?;
        if read == 0 {
            return Err(WadError::Truncated);
        }
        output = &mut output[read..];
    }
    Ok(())
}
