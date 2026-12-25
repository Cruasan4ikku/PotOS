use super::*;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Color {
    pub red: u8,
    pub green: u8,
    pub blue: u8,
}

impl Color {
    pub const fn rgb(red: u8, green: u8, blue: u8) -> Self {
        Self { red, green, blue }
    }
}

pub const BACKGROUND: Color = Color::rgb(15, 17, 21);
pub const PANEL: Color = Color::rgb(25, 28, 34);
pub const TEXT: Color = Color::rgb(235, 237, 241);
pub const MUTED: Color = Color::rgb(143, 149, 160);
pub const ACCENT: Color = Color::rgb(111, 157, 255);
pub const LINK: Color = Color::rgb(143, 178, 255);
pub const FILE_ICON_SHADOW: Color = Color::rgb(92, 113, 137);
pub const FILE_ICON_MID: Color = Color::rgb(151, 174, 199);
pub const FILE_ICON_HIGHLIGHT: Color = Color::rgb(190, 207, 225);
pub const CODE: Color = Color::rgb(174, 196, 235);
pub const BORDER: Color = Color::rgb(50, 56, 68);
pub const SHADOW: Color = Color::rgb(0, 0, 0);

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Rect {
    pub x: usize,
    pub y: usize,
    pub width: usize,
    pub height: usize,
}

impl Rect {
    pub const fn new(x: usize, y: usize, width: usize, height: usize) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    fn right(self) -> usize {
        self.x.saturating_add(self.width)
    }

    fn bottom(self) -> usize {
        self.y.saturating_add(self.height)
    }

    fn contains(self, x: usize, y: usize) -> bool {
        x >= self.x && x < self.right() && y >= self.y && y < self.bottom()
    }

    pub fn union(self, other: Self) -> Self {
        if self.width == 0 || self.height == 0 {
            return other;
        }
        if other.width == 0 || other.height == 0 {
            return self;
        }
        let x = self.x.min(other.x);
        let y = self.y.min(other.y);
        let right = self.right().max(other.right());
        let bottom = self.bottom().max(other.bottom());
        Self::new(x, y, right.saturating_sub(x), bottom.saturating_sub(y))
    }

    pub(super) fn intersect(self, other: Self) -> Self {
        let x = self.x.max(other.x);
        let y = self.y.max(other.y);
        let right = self.right().min(other.right());
        let bottom = self.bottom().min(other.bottom());
        Self::new(x, y, right.saturating_sub(x), bottom.saturating_sub(y))
    }
}

pub struct Cursor {
    x: usize,
    y: usize,
    saved: [Color; CURSOR_SAVE_PIXELS],
    saved_x: usize,
    saved_y: usize,
    saved_width: usize,
    saved_height: usize,
    visible: bool,
}

impl Cursor {
    pub const fn new() -> Self {
        Self {
            x: 0,
            y: 0,
            saved: [BACKGROUND; CURSOR_SAVE_PIXELS],
            saved_x: 0,
            saved_y: 0,
            saved_width: 0,
            saved_height: 0,
            visible: false,
        }
    }

    pub fn position(&self) -> (usize, usize) {
        (self.x, self.y)
    }

    pub fn bounds(&self) -> Option<Rect> {
        self.visible.then_some(Rect::new(
            self.saved_x,
            self.saved_y,
            self.saved_width,
            self.saved_height,
        ))
    }

    pub fn set_position(&mut self, x: usize, y: usize) {
        self.x = x;
        self.y = y;
    }

    pub fn move_to(&mut self, canvas: &mut impl Canvas, x: usize, y: usize) {
        let x = x.min(canvas.width().saturating_sub(1));
        let y = y.min(canvas.height().saturating_sub(1));
        if self.visible && self.x == x && self.y == y {
            return;
        }
        self.hide(canvas);
        self.x = x;
        self.y = y;
        self.show(canvas);
    }

    pub fn hide(&mut self, canvas: &mut impl Canvas) {
        if !self.visible {
            return;
        }
        for row in 0..self.saved_height {
            for column in 0..self.saved_width {
                canvas.put_pixel(
                    self.saved_x + column,
                    self.saved_y + row,
                    self.saved[row * CURSOR_SAVE_SIDE + column],
                );
            }
        }
        self.visible = false;
    }

    pub fn show(&mut self, canvas: &mut impl Canvas) {
        if self.visible || canvas.width() == 0 || canvas.height() == 0 {
            return;
        }
        self.x = self.x.min(canvas.width() - 1);
        self.y = self.y.min(canvas.height() - 1);
        self.saved_x = self.x.saturating_sub(4);
        self.saved_y = self.y;
        self.saved_width = CURSOR_SAVE_SIDE.min(canvas.width() - self.saved_x);
        self.saved_height = CURSOR_SAVE_SIDE.min(canvas.height() - self.saved_y);
        for row in 0..self.saved_height {
            for column in 0..self.saved_width {
                self.saved[row * CURSOR_SAVE_SIDE + column] =
                    canvas.get_pixel(self.saved_x + column, self.saved_y + row);
            }
        }
        draw_pointer(canvas, self.x, self.y);
        self.visible = true;
    }
}

impl Default for Cursor {
    fn default() -> Self {
        Self::new()
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LinkHitbox {
    pub index: usize,
    pub action: crate::document::DocumentAction,
    pub(super) x: usize,
    pub(super) y: usize,
    pub(super) width: usize,
    pub(super) height: usize,
}

impl LinkHitbox {
    fn contains(&self, x: usize, y: usize) -> bool {
        x >= self.x
            && y >= self.y
            && x < self.x.saturating_add(self.width)
            && y < self.y.saturating_add(self.height)
    }

    pub fn bounds(&self) -> Rect {
        Rect::new(self.x, self.y, self.width, self.height)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DocumentLayout {
    pub(super) links: [Option<LinkHitbox>; MAX_DOCUMENT_LINKS],
    hover_regions: [Option<Rect>; MAX_DOCUMENT_HOVER_REGIONS],
    pub(super) link_count: usize,
}

impl Default for DocumentLayout {
    fn default() -> Self {
        Self {
            links: [None; MAX_DOCUMENT_LINKS],
            hover_regions: [None; MAX_DOCUMENT_HOVER_REGIONS],
            link_count: 0,
        }
    }
}

impl DocumentLayout {
    pub fn link_count(&self) -> usize {
        self.link_count
    }

    pub fn link(&self, index: usize) -> Option<LinkHitbox> {
        self.links.get(index).copied().flatten()
    }

    pub fn link_at(&self, x: usize, y: usize) -> Option<LinkHitbox> {
        self.links
            .iter()
            .take(self.link_count)
            .rev()
            .flatten()
            .find(|link| link.contains(x, y))
            .copied()
    }

    pub fn pointer_target_at(&self, x: usize, y: usize) -> Option<usize> {
        self.link_at(x, y).map(|link| link.index).or_else(|| {
            self.hover_regions
                .iter()
                .position(|region| region.map(|bounds| bounds.contains(x, y)).unwrap_or(false))
                .map(|index| MAX_DOCUMENT_LINKS + index)
        })
    }

    pub fn focus_bounds(&self, index: usize) -> Option<Rect> {
        if index < MAX_DOCUMENT_LINKS {
            self.link(index).map(|link| link.bounds())
        } else {
            self.hover_regions
                .get(index - MAX_DOCUMENT_LINKS)
                .copied()
                .flatten()
        }
    }

    pub fn add_link(
        &mut self,
        action: crate::document::DocumentAction,
        x: usize,
        y: usize,
        width: usize,
        height: usize,
    ) {
        if self.link_count == MAX_DOCUMENT_LINKS {
            return;
        }
        self.links[self.link_count] = Some(LinkHitbox {
            index: self.link_count,
            action,
            x,
            y,
            width,
            height,
        });
        self.link_count += 1;
    }

    pub fn add_hover_region(
        &mut self,
        slot: usize,
        x: usize,
        y: usize,
        width: usize,
        height: usize,
    ) -> usize {
        if let Some(region) = self.hover_regions.get_mut(slot) {
            *region = Some(Rect::new(x, y, width, height));
        }
        MAX_DOCUMENT_LINKS + slot
    }

    pub fn append(&mut self, other: Self) {
        for link in other.links.iter().take(other.link_count).flatten() {
            if self.link_count == MAX_DOCUMENT_LINKS {
                return;
            }
            self.links[self.link_count] = Some(LinkHitbox {
                index: self.link_count,
                ..*link
            });
            self.link_count += 1;
        }
        for (index, region) in other.hover_regions.iter().enumerate() {
            if self.hover_regions[index].is_none() {
                self.hover_regions[index] = *region;
            }
        }
    }

    pub(super) fn translate(&mut self, x: usize, y: usize) {
        for link in self.links.iter_mut().take(self.link_count).flatten() {
            link.x = link.x.saturating_add(x);
            link.y = link.y.saturating_add(y);
        }
        for region in self.hover_regions.iter_mut().flatten() {
            region.x = region.x.saturating_add(x);
            region.y = region.y.saturating_add(y);
        }
    }
}

pub trait Canvas {
    fn width(&self) -> usize;
    fn height(&self) -> usize;
    fn put_pixel(&mut self, x: usize, y: usize, color: Color);
    fn get_pixel(&self, x: usize, y: usize) -> Color;

    fn clip_bounds(&self) -> Rect {
        Rect::new(0, 0, self.width(), self.height())
    }

    fn fill_rect(&mut self, x: usize, y: usize, width: usize, height: usize, color: Color) {
        let bounds = self.clip_bounds();
        let left = x.max(bounds.x);
        let top = y.max(bounds.y);
        let right = x.saturating_add(width).min(bounds.right());
        let bottom = y.saturating_add(height).min(bounds.bottom());

        for row in top..bottom {
            for column in left..right {
                self.put_pixel(column, row, color);
            }
        }
    }

    fn blend_pixel(&mut self, x: usize, y: usize, color: Color, alpha: u8) {
        if alpha == 0 || !self.clip_bounds().contains(x, y) {
            return;
        }
        if alpha == u8::MAX {
            self.put_pixel(x, y, color);
            return;
        }

        let background = self.get_pixel(x, y);
        let inverse_alpha = u16::from(u8::MAX - alpha);
        let alpha = u16::from(alpha);
        self.put_pixel(
            x,
            y,
            Color::rgb(
                blend_channel(color.red, background.red, alpha, inverse_alpha),
                blend_channel(color.green, background.green, alpha, inverse_alpha),
                blend_channel(color.blue, background.blue, alpha, inverse_alpha),
            ),
        );
    }
}

pub struct ClippedCanvas<'a, C: Canvas> {
    parent: &'a mut C,
    bounds: Rect,
}

impl<'a, C: Canvas> ClippedCanvas<'a, C> {
    pub fn new(parent: &'a mut C, bounds: Rect) -> Self {
        let bounds = bounds.intersect(parent.clip_bounds());
        Self { parent, bounds }
    }
}

impl<C: Canvas> Canvas for ClippedCanvas<'_, C> {
    fn width(&self) -> usize {
        self.parent.width()
    }

    fn height(&self) -> usize {
        self.parent.height()
    }

    fn clip_bounds(&self) -> Rect {
        self.bounds
    }

    fn put_pixel(&mut self, x: usize, y: usize, color: Color) {
        if self.bounds.contains(x, y) {
            self.parent.put_pixel(x, y, color);
        }
    }

    fn get_pixel(&self, x: usize, y: usize) -> Color {
        self.parent.get_pixel(x, y)
    }
}

pub fn fill_rounded_rect(
    canvas: &mut impl Canvas,
    x: usize,
    y: usize,
    width: usize,
    height: usize,
    radius: usize,
    color: Color,
    alpha: u8,
) {
    let bounds = Rect::new(x, y, width, height).intersect(canvas.clip_bounds());
    let radius = radius.min(width / 2).min(height / 2);
    if bounds.width == 0 || bounds.height == 0 {
        return;
    }
    if radius == 0 || alpha == 0 {
        if alpha == u8::MAX {
            canvas.fill_rect(bounds.x, bounds.y, bounds.width, bounds.height, color);
        } else {
            for py in bounds.y..bounds.bottom() {
                for px in bounds.x..bounds.right() {
                    canvas.blend_pixel(px, py, color, alpha);
                }
            }
        }
        return;
    }

    let radius_squared = (radius * radius) as f32;
    for py in bounds.y..bounds.bottom() {
        for px in bounds.x..bounds.right() {
            let local_x = px - x;
            let local_y = py - y;
            let in_corner = (local_x < radius || local_x >= width - radius)
                && (local_y < radius || local_y >= height - radius);
            if !in_corner {
                canvas.blend_pixel(px, py, color, alpha);
                continue;
            }

            let center_x = if local_x < radius {
                radius as f32
            } else {
                (width - radius) as f32
            };
            let center_y = if local_y < radius {
                radius as f32
            } else {
                (height - radius) as f32
            };
            let mut covered = 0u16;
            for sub_y in [0.125f32, 0.375, 0.625, 0.875] {
                for sub_x in [0.125f32, 0.375, 0.625, 0.875] {
                    let dx = local_x as f32 + sub_x - center_x;
                    let dy = local_y as f32 + sub_y - center_y;
                    if dx * dx + dy * dy <= radius_squared {
                        covered += 1;
                    }
                }
            }
            let coverage = (covered * u16::from(alpha) / 16) as u8;
            canvas.blend_pixel(px, py, color, coverage);
        }
    }
}

fn blend_channel(foreground: u8, background: u8, alpha: u16, inverse_alpha: u16) -> u8 {
    ((u16::from(foreground) * alpha + u16::from(background) * inverse_alpha + 127) / 255) as u8
}

pub struct CanvasView<'a, C: Canvas> {
    pub(super) parent: &'a mut C,
    pub(super) x: usize,
    pub(super) y: usize,
    pub(super) width: usize,
    pub(super) height: usize,
}

impl<C: Canvas> Canvas for CanvasView<'_, C> {
    fn width(&self) -> usize {
        self.width
    }

    fn height(&self) -> usize {
        self.height
    }

    fn clip_bounds(&self) -> Rect {
        let viewport = Rect::new(self.x, self.y, self.width, self.height);
        let bounds = self.parent.clip_bounds().intersect(viewport);
        Rect::new(
            bounds.x.saturating_sub(self.x),
            bounds.y.saturating_sub(self.y),
            bounds.width,
            bounds.height,
        )
    }

    fn put_pixel(&mut self, x: usize, y: usize, color: Color) {
        if self.clip_bounds().contains(x, y) {
            self.parent.put_pixel(self.x + x, self.y + y, color);
        }
    }

    fn get_pixel(&self, x: usize, y: usize) -> Color {
        if x < self.width && y < self.height {
            self.parent.get_pixel(self.x + x, self.y + y)
        } else {
            BACKGROUND
        }
    }
}

pub(super) fn add_link(
    layout: &mut DocumentLayout,
    action: crate::document::DocumentAction,
    x: usize,
    y: usize,
    width: usize,
    height: usize,
) {
    if layout.link_count == MAX_DOCUMENT_LINKS {
        return;
    }
    layout.links[layout.link_count] = Some(LinkHitbox {
        index: layout.link_count,
        action,
        x,
        y,
        width,
        height,
    });
    layout.link_count += 1;
}
