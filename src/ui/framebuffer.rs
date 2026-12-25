use alloc::vec::Vec;
use limine::framebuffer::{Framebuffer, MemoryModel};
use os_kernel::graphics::{Canvas, Color, Rect};

pub struct Console<'a> {
    framebuffer: Framebuffer<'a>,
    backbuffer: Vec<Color>,
    width: usize,
    height: usize,
    pitch: usize,
    red_size: u8,
    red_shift: u8,
    green_size: u8,
    green_shift: u8,
    blue_size: u8,
    blue_shift: u8,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    UnsupportedPixelFormat,
    InvalidDimensions,
    InvalidPitch,
    InvalidColorMasks,
    AddressOverflow,
    BackbufferAllocation,
}

impl<'a> Console<'a> {
    pub fn new(framebuffer: Framebuffer<'a>) -> Result<Self, Error> {
        if framebuffer.memory_model() != MemoryModel::RGB || framebuffer.bpp() != 32 {
            return Err(Error::UnsupportedPixelFormat);
        }

        let width = usize::try_from(framebuffer.width()).map_err(|_| Error::InvalidDimensions)?;
        let height = usize::try_from(framebuffer.height()).map_err(|_| Error::InvalidDimensions)?;
        let pitch = usize::try_from(framebuffer.pitch()).map_err(|_| Error::InvalidPitch)?;
        if width == 0 || height == 0 {
            return Err(Error::InvalidDimensions);
        }

        let row_bytes = width.checked_mul(4).ok_or(Error::InvalidPitch)?;
        if pitch < row_bytes {
            return Err(Error::InvalidPitch);
        }
        let byte_length = pitch.checked_mul(height).ok_or(Error::AddressOverflow)?;
        let address = framebuffer.addr() as usize;
        if address == 0 || address.checked_add(byte_length).is_none() {
            return Err(Error::AddressOverflow);
        }

        let red_size = framebuffer.red_mask_size();
        let red_shift = framebuffer.red_mask_shift();
        let green_size = framebuffer.green_mask_size();
        let green_shift = framebuffer.green_mask_shift();
        let blue_size = framebuffer.blue_mask_size();
        let blue_shift = framebuffer.blue_mask_shift();
        let red_mask = channel_mask(red_size, red_shift).ok_or(Error::InvalidColorMasks)?;
        let green_mask = channel_mask(green_size, green_shift).ok_or(Error::InvalidColorMasks)?;
        let blue_mask = channel_mask(blue_size, blue_shift).ok_or(Error::InvalidColorMasks)?;
        if red_mask & green_mask != 0 || red_mask & blue_mask != 0 || green_mask & blue_mask != 0 {
            return Err(Error::InvalidColorMasks);
        }

        let pixel_count = width.checked_mul(height).ok_or(Error::AddressOverflow)?;
        let mut backbuffer = Vec::new();
        backbuffer
            .try_reserve_exact(pixel_count)
            .map_err(|_| Error::BackbufferAllocation)?;
        backbuffer.resize(pixel_count, Color::rgb(0, 0, 0));

        Ok(Self {
            framebuffer,
            backbuffer,
            width,
            height,
            pitch,
            red_size,
            red_shift,
            green_size,
            green_shift,
            blue_size,
            blue_shift,
        })
    }

    fn pack_color(&self, color: Color) -> u32 {
        channel(color.red, self.red_size, self.red_shift)
            | channel(color.green, self.green_size, self.green_shift)
            | channel(color.blue, self.blue_size, self.blue_shift)
    }

    pub fn address(&self) -> u64 {
        self.framebuffer.addr() as u64
    }

    pub fn width(&self) -> usize {
        self.width
    }

    pub fn height(&self) -> usize {
        self.height
    }

    pub fn pitch(&self) -> usize {
        self.pitch
    }

    pub fn bits_per_pixel(&self) -> u16 {
        self.framebuffer.bpp()
    }

    pub fn present_rect(&mut self, rect: Rect) {
        let left = rect.x.min(self.width);
        let top = rect.y.min(self.height);
        let right = rect.x.saturating_add(rect.width).min(self.width);
        let bottom = rect.y.saturating_add(rect.height).min(self.height);

        for y in top..bottom {
            for x in left..right {
                let offset = y * self.pitch + x * 4;
                let pixel = self.pack_color(self.backbuffer[y * self.width + x]);
                unsafe {
                    self.framebuffer
                        .addr()
                        .add(offset)
                        .cast::<u32>()
                        .write_volatile(pixel);
                }
            }
        }
    }

    pub fn draw_pointer_overlay(&mut self, x: usize, y: usize) {
        let pointer = Color::rgb(255, 255, 255);
        self.write_framebuffer_rect(x, y, 2, 12, pointer);
        self.write_framebuffer_rect(x.saturating_sub(4), y.saturating_add(4), 10, 2, pointer);
    }

    fn write_framebuffer_rect(
        &mut self,
        x: usize,
        y: usize,
        width: usize,
        height: usize,
        color: Color,
    ) {
        let left = x.min(self.width);
        let top = y.min(self.height);
        let right = x.saturating_add(width).min(self.width);
        let bottom = y.saturating_add(height).min(self.height);
        let pixel = self.pack_color(color);

        for row in top..bottom {
            for column in left..right {
                let offset = row * self.pitch + column * 4;
                unsafe {
                    self.framebuffer
                        .addr()
                        .add(offset)
                        .cast::<u32>()
                        .write_volatile(pixel);
                }
            }
        }
    }
}

impl Canvas for Console<'_> {
    fn width(&self) -> usize {
        self.width
    }

    fn height(&self) -> usize {
        self.height
    }

    fn put_pixel(&mut self, x: usize, y: usize, color: Color) {
        if x >= self.width || y >= self.height {
            return;
        }

        self.backbuffer[y * self.width + x] = color;
    }

    fn get_pixel(&self, x: usize, y: usize) -> Color {
        if x >= self.width || y >= self.height {
            return Color::rgb(0, 0, 0);
        }

        self.backbuffer[y * self.width + x]
    }
}

fn channel_mask(size: u8, shift: u8) -> Option<u32> {
    if size == 0 || size > 8 || u16::from(size) + u16::from(shift) > 32 {
        return None;
    }

    Some(((1u32 << size) - 1) << shift)
}

fn channel(value: u8, size: u8, shift: u8) -> u32 {
    let maximum = (1u32 << size) - 1;
    ((u32::from(value) * maximum + 127) / 255) << shift
}
