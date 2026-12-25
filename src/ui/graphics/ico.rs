use super::{Canvas, Color, FILE_ICON_MID};

const HEADER_SIZE: usize = 6;
const ENTRY_SIZE: usize = 16;
const MAX_FRAMES: usize = 64;
const MAX_ICON_SIZE: usize = 256;
const PNG_SIGNATURE: &[u8; 8] = b"\x89PNG\r\n\x1a\n";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    InvalidHeader,
    InvalidDirectory,
    InvalidImage,
    UnsupportedEncoding,
    NoUsableFrame,
    InvalidTargetSize,
    IconTooLarge,
}

#[derive(Clone, Copy)]
pub(super) struct Frame<'a> {
    bytes: &'a [u8],
    width: usize,
    height: usize,
    bits_per_pixel: usize,
    xor_offset: usize,
    xor_stride: usize,
    mask_offset: usize,
    mask_stride: usize,
    has_alpha: bool,
}

impl Frame<'_> {
    #[cfg(test)]
    pub(super) fn dimensions(self) -> (usize, usize) {
        (self.width, self.height)
    }

    fn pixel(self, x: usize, y: usize) -> Pixel {
        let row = self.height - y - 1;
        let pixel_offset = self.xor_offset + row * self.xor_stride + x * (self.bits_per_pixel / 8);
        let alpha = if self.bits_per_pixel == 32 {
            self.bytes[pixel_offset + 3]
        } else {
            u8::MAX
        };
        let transparent = if self.has_alpha {
            alpha == 0
        } else {
            let mask_byte = self.bytes[self.mask_offset + row * self.mask_stride + x / 8];
            mask_byte & (0x80 >> (x % 8)) != 0
        };

        Pixel {
            red: self.bytes[pixel_offset + 2],
            green: self.bytes[pixel_offset + 1],
            blue: self.bytes[pixel_offset],
            alpha: if transparent {
                0
            } else if self.has_alpha {
                alpha
            } else {
                u8::MAX
            },
        }
    }
}

#[derive(Clone, Copy)]
struct Pixel {
    red: u8,
    green: u8,
    blue: u8,
    alpha: u8,
}

#[derive(Clone, Copy)]
struct AxisSample {
    source: u16,
    weights: [i16; 4],
}

#[cfg(test)]
pub(super) fn entry_count(bytes: &[u8]) -> Result<usize, Error> {
    let (count, _) = directory(bytes)?;
    Ok(count)
}

pub(super) fn draw(
    canvas: &mut impl Canvas,
    x: usize,
    y: usize,
    target_size: usize,
    bytes: &[u8],
) -> Result<(), Error> {
    draw_with_transform(canvas, x, y, target_size, bytes, |pixel| pixel)
}

pub(super) fn draw_tinted(
    canvas: &mut impl Canvas,
    x: usize,
    y: usize,
    target_size: usize,
    bytes: &[u8],
) -> Result<(), Error> {
    draw_with_transform(canvas, x, y, target_size, bytes, tint_to_system_palette)
}

fn draw_with_transform(
    canvas: &mut impl Canvas,
    x: usize,
    y: usize,
    target_size: usize,
    bytes: &[u8],
    transform: impl Fn(Pixel) -> Pixel,
) -> Result<(), Error> {
    if target_size == 0 {
        return Err(Error::InvalidTargetSize);
    }

    let clip = canvas.clip_bounds();
    let clip_right = clip.x.saturating_add(clip.width);
    let clip_bottom = clip.y.saturating_add(clip.height);
    if x >= clip_right
        || y >= clip_bottom
        || x.saturating_add(target_size) <= clip.x
        || y.saturating_add(target_size) <= clip.y
    {
        return Ok(());
    }

    let frame = best_frame(bytes, target_size)?;
    let (draw_width, draw_height) = fit_dimensions(frame.width, frame.height, target_size);
    let offset_x = (target_size - draw_width) / 2;
    let offset_y = (target_size - draw_height) / 2;
    let origin_x = x + offset_x;
    let origin_y = y + offset_y;
    let first_x = clip.x.saturating_sub(origin_x).min(draw_width);
    let end_x = clip_right.saturating_sub(origin_x).min(draw_width);
    let first_y = clip.y.saturating_sub(origin_y).min(draw_height);
    let end_y = clip_bottom.saturating_sub(origin_y).min(draw_height);
    if first_x >= end_x || first_y >= end_y {
        return Ok(());
    }

    let mut horizontal_samples = [AxisSample {
        source: 0,
        weights: [0; 4],
    }; MAX_ICON_SIZE];
    for (destination_x, sample) in horizontal_samples
        .iter_mut()
        .enumerate()
        .take(end_x)
        .skip(first_x)
    {
        let (source, fraction) = source_coordinate(destination_x, draw_width, frame.width);
        let weights = cubic_weights(fraction);
        *sample = AxisSample {
            source: source as u16,
            weights: [
                weights[0] as i16,
                weights[1] as i16,
                weights[2] as i16,
                weights[3] as i16,
            ],
        };
    }

    for destination_y in first_y..end_y {
        let (source_y, vertical_fraction) =
            source_coordinate(destination_y, draw_height, frame.height);
        let vertical_weights = cubic_weights(vertical_fraction);
        for (destination_x, horizontal_sample) in horizontal_samples
            .iter()
            .enumerate()
            .take(end_x)
            .skip(first_x)
        {
            let pixel = transform(sample_pixel(
                frame,
                *horizontal_sample,
                source_y,
                &vertical_weights,
            ));
            if pixel.alpha != 0 {
                canvas.blend_pixel(
                    origin_x + destination_x,
                    origin_y + destination_y,
                    Color::rgb(pixel.red, pixel.green, pixel.blue),
                    pixel.alpha,
                );
            }
        }
    }

    Ok(())
}

fn tint_to_system_palette(mut pixel: Pixel) -> Pixel {
    pixel.red = FILE_ICON_MID.red;
    pixel.green = FILE_ICON_MID.green;
    pixel.blue = FILE_ICON_MID.blue;
    pixel
}

pub(super) fn best_frame(bytes: &[u8], target_size: usize) -> Result<Frame<'_>, Error> {
    if target_size == 0 || target_size > MAX_ICON_SIZE {
        return Err(Error::InvalidTargetSize);
    }
    let (count, directory_end) = directory(bytes)?;
    let mut best: Option<(Frame<'_>, (usize, u8, usize))> = None;
    let mut unsupported = false;

    for index in 0..count {
        let entry_start = HEADER_SIZE + index * ENTRY_SIZE;
        let entry = &bytes[entry_start..entry_start + ENTRY_SIZE];
        if entry[3] != 0 {
            return Err(Error::InvalidDirectory);
        }

        let width = if entry[0] == 0 {
            256
        } else {
            usize::from(entry[0])
        };
        let height = if entry[1] == 0 {
            256
        } else {
            usize::from(entry[1])
        };
        let image_size =
            usize::try_from(read_u32(entry, 8)?).map_err(|_| Error::InvalidDirectory)?;
        let image_offset =
            usize::try_from(read_u32(entry, 12)?).map_err(|_| Error::InvalidDirectory)?;
        let image_end = image_offset
            .checked_add(image_size)
            .filter(|end| *end <= bytes.len())
            .ok_or(Error::InvalidDirectory)?;
        if image_offset < directory_end || image_size == 0 {
            return Err(Error::InvalidDirectory);
        }
        let image = &bytes[image_offset..image_end];
        if image.starts_with(PNG_SIGNATURE) {
            unsupported = true;
            continue;
        }

        let frame = match parse_dib(image, width, height) {
            Ok(frame) => frame,
            Err(Error::UnsupportedEncoding) => {
                unsupported = true;
                continue;
            }
            Err(error) => return Err(error),
        };
        let too_small = u8::from(frame.width < target_size || frame.height < target_size);
        let distance = frame.width.abs_diff(target_size) + frame.height.abs_diff(target_size);
        let score = (distance, too_small, frame.width * frame.height);
        if best
            .as_ref()
            .is_none_or(|(_, best_score)| score < *best_score)
        {
            best = Some((frame, score));
        }
    }

    best.map(|(frame, _)| frame).ok_or(if unsupported {
        Error::UnsupportedEncoding
    } else {
        Error::NoUsableFrame
    })
}

fn directory(bytes: &[u8]) -> Result<(usize, usize), Error> {
    if bytes.len() > 16 * 1024 * 1024 {
        return Err(Error::IconTooLarge);
    }
    if bytes.len() < HEADER_SIZE || read_u16(bytes, 0)? != 0 || read_u16(bytes, 2)? != 1 {
        return Err(Error::InvalidHeader);
    }

    let count = usize::from(read_u16(bytes, 4)?);
    if count == 0 || count > MAX_FRAMES {
        return Err(Error::InvalidDirectory);
    }
    let end = HEADER_SIZE
        .checked_add(count * ENTRY_SIZE)
        .filter(|end| *end <= bytes.len())
        .ok_or(Error::InvalidDirectory)?;
    Ok((count, end))
}

fn parse_dib(image: &[u8], width: usize, height: usize) -> Result<Frame<'_>, Error> {
    if image.len() < 40 {
        return Err(Error::InvalidImage);
    }

    let header_size = usize::try_from(read_u32(image, 0)?).map_err(|_| Error::InvalidImage)?;
    let dib_width = read_i32(image, 4)?;
    let dib_height = read_i32(image, 8)?;
    let planes = read_u16(image, 12)?;
    let bits_per_pixel = usize::from(read_u16(image, 14)?);
    let compression = read_u32(image, 16)?;

    if header_size < 40 || header_size > image.len() || dib_width <= 0 || dib_height <= 0 {
        return Err(Error::InvalidImage);
    }
    let dib_width = usize::try_from(dib_width).map_err(|_| Error::InvalidImage)?;
    let dib_height = usize::try_from(dib_height).map_err(|_| Error::InvalidImage)?;
    if dib_height % 2 != 0 || dib_height / 2 != height || dib_width != width {
        return Err(Error::InvalidImage);
    }
    if width == 0 || height == 0 || width > MAX_ICON_SIZE || height > MAX_ICON_SIZE || planes != 1 {
        return Err(Error::InvalidImage);
    }
    if !matches!(bits_per_pixel, 24 | 32) || compression != 0 {
        return Err(Error::UnsupportedEncoding);
    }

    let row_bits = width
        .checked_mul(bits_per_pixel)
        .ok_or(Error::InvalidImage)?;
    let xor_stride = row_bits
        .checked_add(31)
        .map(|bits| bits / 32 * 4)
        .ok_or(Error::InvalidImage)?;
    let xor_size = xor_stride.checked_mul(height).ok_or(Error::InvalidImage)?;
    let mask_stride = width
        .checked_add(31)
        .map(|bits| bits / 32 * 4)
        .ok_or(Error::InvalidImage)?;
    let mask_size = mask_stride.checked_mul(height).ok_or(Error::InvalidImage)?;
    let xor_offset = header_size;
    let mask_offset = xor_offset
        .checked_add(xor_size)
        .filter(|end| *end <= image.len())
        .ok_or(Error::InvalidImage)?;
    let image_end = mask_offset
        .checked_add(mask_size)
        .filter(|end| *end <= image.len())
        .ok_or(Error::InvalidImage)?;
    let _ = image_end;

    let has_alpha = bits_per_pixel == 32
        && (0..height).any(|row| {
            (0..width).any(|column| image[xor_offset + row * xor_stride + column * 4 + 3] != 0)
        });

    Ok(Frame {
        bytes: image,
        width,
        height,
        bits_per_pixel,
        xor_offset,
        xor_stride,
        mask_offset,
        mask_stride,
        has_alpha,
    })
}

fn fit_dimensions(width: usize, height: usize, target: usize) -> (usize, usize) {
    if width >= height {
        (target, (target * height / width).max(1))
    } else {
        ((target * width / height).max(1), target)
    }
}

fn source_coordinate(
    destination: usize,
    destination_size: usize,
    source_size: usize,
) -> (usize, u16) {
    let position = ((destination * 2 + 1) * source_size * 128 / destination_size)
        .saturating_sub(128)
        .min((source_size - 1) * 256);
    let lower = position / 256;
    (lower, (position % 256) as u16)
}

fn cubic_weights(fraction: u16) -> [i64; 4] {
    let scale = 256_i64;
    let position = i64::from(fraction);
    let position_squared = position * position;
    let position_cubed = position_squared * position;
    let scale_squared = scale * scale;
    let denominator = 2 * scale_squared;
    let mut weights = [
        (-position * scale_squared + 2 * position_squared * scale - position_cubed) / denominator,
        (2 * scale_squared - 5 * position_squared * scale + 3 * position_cubed) / denominator,
        (position * scale_squared + 4 * position_squared * scale - 3 * position_cubed)
            / denominator,
        (-position_squared * scale + position_cubed) / denominator,
    ];
    weights[1] += scale - weights.iter().sum::<i64>();
    weights
}

fn sample_pixel(
    frame: Frame<'_>,
    horizontal: AxisSample,
    source_y: usize,
    vertical_weights: &[i64; 4],
) -> Pixel {
    let mut alpha = 0_i64;
    let mut channels = [0_i64; 3];

    for (vertical_index, vertical_weight) in vertical_weights.iter().enumerate() {
        let sample_y = source_y
            .saturating_add(vertical_index)
            .saturating_sub(1)
            .min(frame.height - 1);
        for (horizontal_index, horizontal_weight) in horizontal.weights.iter().enumerate() {
            let sample_x = usize::from(horizontal.source)
                .saturating_add(horizontal_index)
                .saturating_sub(1)
                .min(frame.width - 1);
            let pixel = frame.pixel(sample_x, sample_y);
            let weight = i64::from(*horizontal_weight) * *vertical_weight;
            let weighted_alpha = i64::from(pixel.alpha) * weight;
            alpha += weighted_alpha;
            channels[0] += i64::from(pixel.red) * weighted_alpha;
            channels[1] += i64::from(pixel.green) * weighted_alpha;
            channels[2] += i64::from(pixel.blue) * weighted_alpha;
        }
    }

    if alpha <= 0 {
        return Pixel {
            red: 0,
            green: 0,
            blue: 0,
            alpha: 0,
        };
    }

    let channel = |value: i64| ((value + alpha / 2) / alpha).clamp(0, i64::from(u8::MAX)) as u8;

    Pixel {
        red: channel(channels[0]),
        green: channel(channels[1]),
        blue: channel(channels[2]),
        alpha: ((alpha + 32_768) / 65_536).clamp(0, i64::from(u8::MAX)) as u8,
    }
}

fn read_u16(bytes: &[u8], offset: usize) -> Result<u16, Error> {
    let bytes = bytes.get(offset..offset + 2).ok_or(Error::InvalidHeader)?;
    Ok(u16::from_le_bytes([bytes[0], bytes[1]]))
}

fn read_u32(bytes: &[u8], offset: usize) -> Result<u32, Error> {
    let bytes = bytes.get(offset..offset + 4).ok_or(Error::InvalidImage)?;
    Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

fn read_i32(bytes: &[u8], offset: usize) -> Result<i32, Error> {
    read_u32(bytes, offset).map(|value| value as i32)
}

#[cfg(test)]
mod tests {
    use super::{Error, best_frame, cubic_weights, draw, entry_count};
    use crate::graphics::{Canvas, Color};
    use std::vec;
    use std::vec::Vec;

    struct TestCanvas {
        size: usize,
        pixels: Vec<Color>,
    }

    impl TestCanvas {
        fn new(size: usize) -> Self {
            Self {
                size,
                pixels: vec![Color::rgb(0, 0, 0); size * size],
            }
        }

        fn pixel(&self, x: usize, y: usize) -> Color {
            self.pixels[y * self.size + x]
        }
    }

    impl Canvas for TestCanvas {
        fn width(&self) -> usize {
            self.size
        }

        fn height(&self) -> usize {
            self.size
        }

        fn put_pixel(&mut self, x: usize, y: usize, color: Color) {
            if x < self.width() && y < self.height() {
                let index = y * self.size + x;
                self.pixels[index] = color;
            }
        }

        fn get_pixel(&self, x: usize, y: usize) -> Color {
            self.pixels[y * self.width() + x]
        }
    }

    fn icon_with_frames(sizes: &[usize]) -> Vec<u8> {
        let directory_end = 6 + sizes.len() * 16;
        let mut frames = Vec::new();
        let mut entries = Vec::new();
        let mut offset = directory_end;

        for size in sizes {
            let xor_size = size * size * 4;
            let mask_stride = (size + 31) / 32 * 4;
            let frame_size = 40 + xor_size + mask_stride * size;
            let mut frame = vec![0; frame_size];
            frame[0..4].copy_from_slice(&40u32.to_le_bytes());
            frame[4..8].copy_from_slice(&(*size as i32).to_le_bytes());
            frame[8..12].copy_from_slice(&((*size * 2) as i32).to_le_bytes());
            frame[12..14].copy_from_slice(&1u16.to_le_bytes());
            frame[14..16].copy_from_slice(&32u16.to_le_bytes());
            for pixel in frame[40..40 + xor_size].chunks_exact_mut(4) {
                pixel.copy_from_slice(&[30, 60, 90, 255]);
            }
            entries.push((*size as u8, frame_size as u32, offset as u32));
            offset += frame_size;
            frames.push(frame);
        }

        let mut bytes = vec![0; directory_end];
        bytes[2..4].copy_from_slice(&1u16.to_le_bytes());
        bytes[4..6].copy_from_slice(&(sizes.len() as u16).to_le_bytes());
        for (index, (size, frame_size, frame_offset)) in entries.iter().enumerate() {
            let start = 6 + index * 16;
            bytes[start] = *size;
            bytes[start + 1] = *size;
            bytes[start + 4..start + 6].copy_from_slice(&1u16.to_le_bytes());
            bytes[start + 6..start + 8].copy_from_slice(&32u16.to_le_bytes());
            bytes[start + 8..start + 12].copy_from_slice(&frame_size.to_le_bytes());
            bytes[start + 12..start + 16].copy_from_slice(&frame_offset.to_le_bytes());
        }
        for frame in frames {
            bytes.extend_from_slice(&frame);
        }
        bytes
    }

    #[test]
    fn selects_closest_resolution_and_renders_pixels() {
        let icon = icon_with_frames(&[16, 32, 64]);
        let frame = best_frame(&icon, 28).unwrap();
        assert_eq!(frame.dimensions(), (32, 32));
        assert_eq!(entry_count(&icon), Ok(3));

        let mut canvas = TestCanvas::new(32);
        draw(&mut canvas, 0, 0, 32, &icon).unwrap();
        assert_eq!(canvas.pixel(16, 16), Color::rgb(90, 60, 30));
    }

    #[test]
    fn themed_rendering_uses_one_shared_icon_color() {
        for source in [
            super::Pixel {
                red: 0,
                green: 0,
                blue: 0,
                alpha: 255,
            },
            super::Pixel {
                red: 255,
                green: 30,
                blue: 180,
                alpha: 128,
            },
        ] {
            let tinted = super::tint_to_system_palette(source);
            assert_eq!(
                (tinted.red, tinted.green, tinted.blue, tinted.alpha),
                (151, 174, 199, source.alpha)
            );
        }

        let icon = icon_with_frames(&[16]);
        let mut canvas = TestCanvas::new(16);
        super::draw_tinted(&mut canvas, 0, 0, 16, &icon).unwrap();
        assert_eq!(canvas.pixel(8, 8), super::FILE_ICON_MID);
    }

    #[test]
    fn cubic_filter_weights_are_normalized_and_sharpen_midpoints() {
        let weights = cubic_weights(128);
        assert_eq!(weights, [-16, 144, 144, -16]);
        assert_eq!(weights.iter().sum::<i64>(), 256);
    }

    #[test]
    fn rejects_invalid_and_unsupported_icons() {
        assert_eq!(best_frame(&[], 32).err(), Some(Error::InvalidHeader));

        let mut unsupported = icon_with_frames(&[16]);
        unsupported[22 + 14..22 + 16].copy_from_slice(&8u16.to_le_bytes());
        assert_eq!(
            best_frame(&unsupported, 16).err(),
            Some(Error::UnsupportedEncoding)
        );
    }

    #[test]
    fn rejects_truncated_frames_and_invalid_target_sizes() {
        let mut icon = icon_with_frames(&[16]);
        icon.truncate(icon.len() - 1);
        assert_eq!(best_frame(&icon, 16).err(), Some(Error::InvalidDirectory));

        let complete = icon_with_frames(&[16]);
        assert_eq!(
            best_frame(&complete, 0).err(),
            Some(Error::InvalidTargetSize)
        );
        assert_eq!(entry_count(&complete), Ok(1));
    }
}
