use super::state::Navigation;
use os_kernel::document::DocumentAction;
use os_kernel::graphics::{self, Canvas, Color, DocumentLayout, Rect};
use os_kernel::memory::MemorySummary;

const BACKGROUND: Color = Color::rgb(10, 15, 20);
const SECTION: Color = Color::rgb(111, 157, 255);

pub(super) fn render(
    canvas: &mut impl Canvas,
    navigation: &Navigation,
    focused_link: Option<usize>,
    bounds: Rect,
    summary: MemorySummary,
) -> DocumentLayout {
    graphics::render_window_custom_at(canvas, "Settings", focused_link, bounds, |view| {
        let width = view.width();
        let height = view.height();
        let right = width.saturating_sub(12);
        let mut layout = DocumentLayout::default();
        view.fill_rect(0, 0, width, height, BACKGROUND);

        graphics::draw_text(view, 8, 8, "Display", SECTION, 1, right);
        graphics::draw_text(
            view,
            8,
            27,
            "Resolution (Limine):",
            graphics::MUTED,
            1,
            right,
        );
        let mut dimension = [0; 24];
        let dimension_length = write_dimensions(
            navigation.display_width,
            navigation.display_height,
            &mut dimension,
        );
        draw_bytes(
            view,
            168,
            27,
            &dimension[..dimension_length],
            graphics::TEXT,
            right,
        );
        graphics::draw_text(
            view,
            8,
            46,
            "Pixel format: RGB depth:",
            graphics::TEXT,
            1,
            right,
        );
        let mut depth = [0; 8];
        let depth_length = write_decimal(u64::from(navigation.display_bits_per_pixel), &mut depth);
        draw_bytes(view, 216, 46, &depth[..depth_length], graphics::TEXT, right);
        graphics::draw_text(
            view,
            216 + depth_length * 8 + 4,
            46,
            "bpp",
            graphics::TEXT,
            1,
            right,
        );
        graphics::draw_text(
            view,
            8,
            65,
            "Framebuffer address:",
            graphics::MUTED,
            1,
            right,
        );
        let mut address = [0; 18];
        let address_length = write_hex(navigation.display_address, &mut address);
        draw_bytes(
            view,
            176,
            65,
            &address[..address_length],
            graphics::TEXT,
            right,
        );
        graphics::draw_text(view, 8, 84, "Pitch:", graphics::MUTED, 1, right);
        let mut pitch = [0; 24];
        let pitch_length = write_decimal(navigation.display_pitch as u64, &mut pitch);
        draw_bytes(view, 62, 84, &pitch[..pitch_length], graphics::TEXT, right);
        graphics::draw_text(
            view,
            62 + pitch_length * 8 + 4,
            84,
            "bytes/row",
            graphics::TEXT,
            1,
            right,
        );
        graphics::draw_text(
            view,
            8,
            103,
            "Video mode is selected at boot it cannot change live.",
            graphics::MUTED,
            1,
            right,
        );
        view.fill_rect(8, 123, right.saturating_sub(8), 1, Color::rgb(43, 53, 67));

        graphics::draw_text(view, 8, 133, "Sound", SECTION, 1, right);
        if crate::audio_service::device_available() {
            graphics::draw_text(
                view,
                8,
                152,
                "Intel HDA output: ready",
                graphics::TEXT,
                1,
                right,
            );
        } else {
            graphics::draw_text(
                view,
                8,
                152,
                "Audio output: no supported device detected",
                graphics::MUTED,
                1,
                right,
            );
        }
        graphics::draw_text(view, 8, 171, "Volume:", graphics::MUTED, 1, right);
        let volume = crate::audio_service::master_volume();
        let mut volume_text = [0; 4];
        let volume_length = write_decimal(u64::from(volume), &mut volume_text);
        draw_bytes(
            view,
            68,
            171,
            &volume_text[..volume_length],
            graphics::TEXT,
            right,
        );
        graphics::draw_text(
            view,
            68 + volume_length * 8 + 4,
            171,
            "%",
            graphics::TEXT,
            1,
            right,
        );
        draw_volume_button(
            view,
            &mut layout,
            focused_link,
            8,
            190,
            "-",
            DocumentAction::SettingsVolumeDown,
        );
        draw_volume_button(
            view,
            &mut layout,
            focused_link,
            52,
            190,
            "+",
            DocumentAction::SettingsVolumeUp,
        );
        graphics::draw_text(
            view,
            96,
            197,
            "OS mix resets on reboot.",
            graphics::MUTED,
            1,
            right,
        );
        view.fill_rect(8, 222, right.saturating_sub(8), 1, Color::rgb(43, 53, 67));

        graphics::draw_text(view, 8, 232, "Memory", SECTION, 1, right);
        graphics::draw_text(view, 8, 251, "Usable at boot:", graphics::MUTED, 1, right);
        let mut total_memory = [0; 24];
        let total_length =
            write_decimal(summary.allocatable_bytes / (1024 * 1024), &mut total_memory);
        draw_bytes(
            view,
            140,
            251,
            &total_memory[..total_length],
            graphics::TEXT,
            right,
        );
        graphics::draw_text(
            view,
            140 + total_length * 8 + 4,
            251,
            "MiB",
            graphics::TEXT,
            1,
            right,
        );
        graphics::draw_text(
            view,
            8,
            270,
            "Currently available:",
            graphics::MUTED,
            1,
            right,
        );
        if let Some(used) = navigation.used_memory_bytes {
            let available = summary.allocatable_bytes.saturating_sub(used);
            let mut available_memory = [0; 24];
            let available_length = write_decimal(available / (1024 * 1024), &mut available_memory);
            draw_bytes(
                view,
                174,
                270,
                &available_memory[..available_length],
                graphics::TEXT,
                right,
            );
            graphics::draw_text(
                view,
                174 + available_length * 8 + 4,
                270,
                "MiB",
                graphics::TEXT,
                1,
                right,
            );
        } else {
            graphics::draw_text(view, 174, 270, "unavailable", graphics::MUTED, 1, right);
        }
        view.fill_rect(8, 291, right.saturating_sub(8), 1, Color::rgb(43, 53, 67));

        graphics::draw_text(
            view,
            8,
            301,
            "System and included software",
            SECTION,
            1,
            right,
        );
        let system_prefix = concat!(
            "PotOS ",
            env!("CARGO_PKG_VERSION"),
            " | x86_64 | schedulers:"
        );
        let mut cpu_count = [0; 8];
        let cpu_count_length =
            write_decimal(crate::smp::scheduler_cpu_count() as u64, &mut cpu_count);
        let mut system_info = [0; 64];
        let mut system_info_length = system_prefix.len();
        system_info[..system_info_length].copy_from_slice(system_prefix.as_bytes());
        system_info[system_info_length] = b' ';
        system_info_length += 1;
        system_info[system_info_length..system_info_length + cpu_count_length]
            .copy_from_slice(&cpu_count[..cpu_count_length]);
        system_info_length += cpu_count_length;
        draw_bytes(
            view,
            8,
            320,
            &system_info[..system_info_length],
            graphics::MUTED,
            right,
        );
        graphics::draw_text(
            view,
            8,
            339,
            "Terminal, Files, Text Editor, Settings, System",
            graphics::TEXT,
            1,
            right,
        );
        graphics::draw_text(
            view,
            8,
            358,
            "Doom runtime (requires a user-provided IWAD)",
            graphics::TEXT,
            1,
            right,
        );
        let storage_status = if crate::fs_service::device_info().is_some() {
            "Storage: VirtIO block device detected"
        } else {
            "Storage: no VirtIO block device detected"
        };
        graphics::draw_text(view, 8, 377, storage_status, graphics::MUTED, 1, right);
        layout
    })
}

fn draw_volume_button(
    canvas: &mut impl Canvas,
    layout: &mut DocumentLayout,
    focused_link: Option<usize>,
    x: usize,
    y: usize,
    label: &str,
    action: DocumentAction,
) {
    let index = layout.link_count();
    graphics::fill_rounded_rect(
        canvas,
        x,
        y,
        36,
        26,
        4,
        if focused_link == Some(index) {
            Color::rgb(45, 63, 84)
        } else {
            Color::rgb(30, 39, 51)
        },
        u8::MAX,
    );
    graphics::draw_text(canvas, x + 13, y + 6, label, graphics::TEXT, 1, x + 32);
    layout.add_link(action, x, y, 36, 26);
}

fn draw_bytes(
    canvas: &mut impl Canvas,
    x: usize,
    y: usize,
    bytes: &[u8],
    color: Color,
    right: usize,
) {
    if let Ok(text) = core::str::from_utf8(bytes) {
        graphics::draw_text(canvas, x, y, text, color, 1, right);
    }
}

fn write_dimensions(width: usize, height: usize, output: &mut [u8]) -> usize {
    let mut length = write_decimal(width as u64, output);
    output[length..length + 3].copy_from_slice(b" x ");
    length += 3;
    length += write_decimal(height as u64, &mut output[length..]);
    length
}

fn write_decimal(mut value: u64, output: &mut [u8]) -> usize {
    let mut digits = [0; 20];
    let mut start = digits.len();
    loop {
        start -= 1;
        digits[start] = b'0' + (value % 10) as u8;
        value /= 10;
        if value == 0 {
            break;
        }
    }
    let length = digits.len() - start;
    output[..length].copy_from_slice(&digits[start..]);
    length
}

fn write_hex(value: u64, output: &mut [u8]) -> usize {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    output[..2].copy_from_slice(b"0x");
    let mut started = false;
    let mut length = 2;
    for shift in (0..64).rev().step_by(4) {
        let nibble = ((value >> shift) & 0xF) as usize;
        if nibble != 0 || started || shift == 0 {
            output[length] = HEX[nibble];
            length += 1;
            started = true;
        }
    }
    length
}
