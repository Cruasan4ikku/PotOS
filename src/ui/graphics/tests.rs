use super::*;
use crate::document::{DocumentAction, Node};
use std::vec;
use std::vec::Vec;

struct TestCanvas {
    width: usize,
    height: usize,
    pixels: Vec<Color>,
}

impl TestCanvas {
    fn new(width: usize, height: usize) -> Self {
        Self {
            width,
            height,
            pixels: vec![BACKGROUND; width * height],
        }
    }
}

impl Canvas for TestCanvas {
    fn width(&self) -> usize {
        self.width
    }

    fn height(&self) -> usize {
        self.height
    }

    fn put_pixel(&mut self, x: usize, y: usize, color: Color) {
        if x < self.width && y < self.height {
            self.pixels[y * self.width + x] = color;
        }
    }

    fn get_pixel(&self, x: usize, y: usize) -> Color {
        self.pixels[y * self.width + x]
    }
}

#[test]
fn file_theme_icons_render_distinct_sixteen_pixel_sprites() {
    let icons = [
        FileIcon::Folder,
        FileIcon::Home,
        FileIcon::ThisPc,
        FileIcon::Desktop,
        FileIcon::Trash,
        FileIcon::Disk,
        FileIcon::Documents,
        FileIcon::Up,
        FileIcon::Refresh,
        FileIcon::CreateFile,
        FileIcon::Rename,
        FileIcon::Executable,
        FileIcon::Text,
        FileIcon::Generic,
        FileIcon::Plus,
    ];
    let mut sprites = Vec::new();
    for icon in icons {
        let mut canvas = TestCanvas::new(16, 16);
        draw_file_icon(&mut canvas, 0, 0, 16, icon);
        assert!(canvas.pixels.iter().any(|pixel| *pixel != BACKGROUND));
        assert!(
            !sprites.contains(&canvas.pixels),
            "duplicate sprite for {icon:?}"
        );
        sprites.push(canvas.pixels);
    }
}

#[test]
fn desktop_shortcut_uses_the_desktop_ico_asset() {
    let mut actual = TestCanvas::new(16, 16);
    let mut expected = TestCanvas::new(16, 16);
    draw_file_icon(&mut actual, 0, 0, 16, FileIcon::Desktop);
    super::ico::draw_tinted(
        &mut expected,
        0,
        0,
        16,
        include_bytes!("../../../assets/icons/dekstop.ico"),
    )
    .unwrap();

    assert_eq!(actual.pixels, expected.pixels);
}

#[test]
fn this_pc_uses_its_dedicated_ico_asset() {
    let mut actual = TestCanvas::new(16, 16);
    let mut expected = TestCanvas::new(16, 16);
    draw_file_icon(&mut actual, 0, 0, 16, FileIcon::ThisPc);
    super::ico::draw_tinted(
        &mut expected,
        0,
        0,
        16,
        include_bytes!("../../../assets/icons/this pc.ico"),
    )
    .unwrap();

    assert_eq!(actual.pixels, expected.pixels);
}

#[test]
fn rendering_documents_draws_typed_links() {
    let nodes = [
        Node::Heading("Welcome"),
        Node::Link {
            label: "Open memory",
            action: DocumentAction::Memory,
        },
        Node::Metric {
            label: "Available memory",
            value: 128,
            format: NumberFormat::Decimal,
            unit: "MiB",
        },
    ];
    let document = Document {
        title: "Test document",
        nodes: &nodes,
    };
    let mut canvas = TestCanvas::new(320, 200);

    render_document(&mut canvas, &document);

    assert!(canvas.pixels.contains(&LINK));
    assert!(canvas.pixels.contains(&ACCENT));
    assert_eq!(canvas.pixels[199 * 320 + 319], BACKGROUND);
}

#[test]
fn focused_link_is_visually_highlighted() {
    let nodes = [Node::Link {
        label: "Open memory",
        action: DocumentAction::Memory,
    }];
    let document = Document {
        title: "Test document",
        nodes: &nodes,
    };
    let mut canvas = TestCanvas::new(320, 200);

    render_document_with_focus(&mut canvas, &document, Some(0));

    assert_eq!(canvas.pixels[89 * 320 + 20], ACCENT);
}

#[test]
fn focus_can_highlight_a_later_link() {
    let nodes = [
        Node::Link {
            label: "First link",
            action: DocumentAction::Memory,
        },
        Node::Link {
            label: "Second link",
            action: DocumentAction::Help,
        },
    ];
    let document = Document {
        title: "Test document",
        nodes: &nodes,
    };
    let mut canvas = TestCanvas::new(320, 200);

    render_document_with_focus(&mut canvas, &document, Some(1));

    assert_eq!(canvas.pixels[120 * 320 + 20], ACCENT);
    assert_eq!(canvas.pixels[100 * 320 + 20], BACKGROUND);
}

#[test]
fn link_layout_hit_tests_each_link() {
    let nodes = [
        Node::Link {
            label: "Memory",
            action: DocumentAction::Memory,
        },
        Node::Link {
            label: "Help",
            action: DocumentAction::Help,
        },
    ];
    let document = Document {
        title: "Test document",
        nodes: &nodes,
    };
    let mut canvas = TestCanvas::new(320, 200);

    let layout = render_document_with_focus(&mut canvas, &document, None);

    assert_eq!(layout.link_count(), 2);
    assert_eq!(
        layout.link_at(25, 100).map(|link| link.action),
        Some(DocumentAction::Memory)
    );
    assert_eq!(
        layout.link_at(25, 120).map(|link| link.action),
        Some(DocumentAction::Help)
    );
    assert_eq!(layout.link_at(10, 100), None);
}

#[test]
fn command_line_is_clipped_to_its_bottom_bar() {
    let mut canvas = TestCanvas::new(200, 100);

    render_command_line(&mut canvas, b"mem", true);

    assert_eq!(canvas.pixels[20 * 200], MUTED);
    assert_eq!(canvas.pixels[21 * 200], PANEL);
    assert_eq!(canvas.pixels[63 * 200], BACKGROUND);
    assert!((28..52).any(|y| { (12..80).any(|x| canvas.pixels[y * 200 + x] != PANEL) }));
}

#[test]
fn empty_command_line_does_not_cover_the_desktop() {
    let mut canvas = TestCanvas::new(200, 100);
    canvas.fill_rect(0, 0, 200, 100, BACKGROUND);

    render_command_line(&mut canvas, &[], false);

    assert!(canvas.pixels.iter().all(|pixel| *pixel == BACKGROUND));
}

#[test]
fn enabled_empty_command_line_shows_the_console_prompt() {
    let mut canvas = TestCanvas::new(200, 100);
    canvas.fill_rect(0, 0, 200, 100, BACKGROUND);

    render_command_line(&mut canvas, &[], true);

    assert_eq!(canvas.pixels[20 * 200], MUTED);
    assert_eq!(canvas.pixels[21 * 200], PANEL);
    assert!((28..52).any(|y| (12..48).any(|x| canvas.pixels[y * 200 + x] != PANEL)));
}

#[test]
fn rectangles_are_clipped_to_canvas_bounds() {
    let mut canvas = TestCanvas::new(8, 8);

    canvas.fill_rect(6, 6, usize::MAX, usize::MAX, LINK);

    assert_eq!(canvas.pixels[7 * 8 + 7], LINK);
    assert_eq!(canvas.pixels[5 * 8 + 5], BACKGROUND);
}

#[test]
fn clipped_canvas_only_updates_its_dirty_rectangle() {
    let mut canvas = TestCanvas::new(12, 12);
    {
        let mut clipped = ClippedCanvas::new(&mut canvas, Rect::new(4, 3, 3, 5));
        clipped.fill_rect(0, 0, 12, 12, ACCENT);
    }

    for y in 0..12 {
        for x in 0..12 {
            let expected = if (4..7).contains(&x) && (3..8).contains(&y) {
                ACCENT
            } else {
                BACKGROUND
            };
            assert_eq!(canvas.get_pixel(x, y), expected);
        }
    }
}

#[test]
fn clipped_desktop_redraw_matches_a_full_hover_redraw() {
    let mut partial = TestCanvas::new(800, 600);
    let layout = render_desktop(&mut partial, None);
    let dirty = layout.link(0).unwrap().bounds();
    let mut expected = TestCanvas::new(800, 600);
    render_desktop(&mut expected, Some(0));
    {
        let mut clipped = ClippedCanvas::new(&mut partial, dirty);
        render_desktop(&mut clipped, Some(0));
    }

    assert_eq!(partial.pixels, expected.pixels);
}

#[test]
fn clipped_window_redraw_matches_a_full_hover_redraw() {
    let document = Document {
        title: "Test window",
        nodes: &[Node::Link {
            label: "Open memory",
            action: DocumentAction::Memory,
        }],
    };
    let mut partial = TestCanvas::new(800, 600);
    let layout = render_window(&mut partial, &document, None, false);
    let dirty = layout.link(0).unwrap().bounds();
    let mut expected = TestCanvas::new(800, 600);
    render_window(&mut expected, &document, Some(0), false);
    {
        let mut clipped = ClippedCanvas::new(&mut partial, dirty);
        render_window(&mut clipped, &document, Some(0), false);
    }

    assert_eq!(partial.pixels, expected.pixels);
}

#[test]
fn taskbar_menu_damage_covers_all_start_menu_changes() {
    let mut partial = TestCanvas::new(800, 600);
    render_desktop(&mut partial, None);
    render_taskbar(&mut partial, None, 0, None, false, false);
    let damage = taskbar_menu_damage(800, 600, false);

    let mut expected = TestCanvas::new(800, 600);
    render_desktop(&mut expected, None);
    render_taskbar(&mut expected, None, 0, None, true, false);
    {
        let mut clipped = ClippedCanvas::new(&mut partial, damage);
        render_desktop(&mut clipped, None);
        render_taskbar(&mut clipped, None, 0, None, true, false);
    }

    assert_eq!(partial.pixels, expected.pixels);
}

#[test]
fn cursor_move_restores_the_previous_background() {
    let mut canvas = TestCanvas::new(40, 40);
    canvas.fill_rect(0, 0, 40, 40, Color::rgb(40, 60, 80));
    let original = canvas.pixels.clone();
    let mut cursor = Cursor::new();

    cursor.move_to(&mut canvas, 10, 10);
    assert_eq!(canvas.get_pixel(10, 10), Color::rgb(255, 255, 255));
    cursor.move_to(&mut canvas, 24, 20);
    assert_eq!(canvas.get_pixel(10, 10), original[10 * 40 + 10]);
    assert_eq!(canvas.get_pixel(24, 20), Color::rgb(255, 255, 255));
    cursor.hide(&mut canvas);

    assert_eq!(canvas.pixels, original);
}

#[test]
fn alpha_blending_interpolates_between_source_and_destination() {
    let mut canvas = TestCanvas::new(1, 1);
    canvas.put_pixel(0, 0, Color::rgb(20, 40, 60));

    canvas.blend_pixel(0, 0, Color::rgb(220, 200, 180), 128);

    assert_eq!(canvas.get_pixel(0, 0), Color::rgb(120, 120, 120));
}

#[test]
fn rounded_rect_clips_corners_and_fills_its_center() {
    let mut canvas = TestCanvas::new(10, 10);

    fill_rounded_rect(&mut canvas, 1, 1, 8, 8, 3, ACCENT, u8::MAX);

    assert_eq!(canvas.get_pixel(1, 1), BACKGROUND);
    assert_eq!(canvas.get_pixel(5, 5), ACCENT);
    assert!(canvas.get_pixel(2, 1) != BACKGROUND);
}

#[test]
fn rounded_window_exposes_interactive_title_controls() {
    let document = Document {
        title: "Test window",
        nodes: &[Node::Paragraph("Window contents")],
    };
    let mut canvas = TestCanvas::new(800, 600);

    let layout = render_window(&mut canvas, &document, None, false);

    assert_eq!(
        layout.link_at(710, 130).map(|link| link.action),
        Some(DocumentAction::WindowClose)
    );
    assert!(canvas.pixels.contains(&BORDER));
    assert!(
        canvas
            .pixels
            .iter()
            .any(|pixel| *pixel != BACKGROUND && *pixel != PANEL)
    );
}

#[test]
fn window_bounds_cascade_without_covering_the_taskbar() {
    let first = window_bounds(800, 600, false, 0);
    let second = window_bounds(800, 600, false, 1);

    assert_ne!(first, second);
    assert!(second.x > first.x);
    assert!(second.y > first.y);
    assert!(second.y + second.height <= 560);
}

#[test]
fn dragged_window_bounds_stay_inside_the_desktop() {
    let bounds = window_bounds_at(800, 600, false, usize::MAX, usize::MAX);

    assert_eq!(bounds.x + bounds.width, 800);
    assert!(bounds.y + bounds.height <= 560);
}

#[test]
fn later_window_links_take_pointer_priority_when_windows_overlap() {
    let mut layout = DocumentLayout::default();
    layout.add_link(DocumentAction::Terminal, 10, 10, 40, 40);
    layout.add_link(DocumentAction::Files, 20, 20, 40, 40);

    assert_eq!(
        layout.link_at(25, 25).map(|link| link.action),
        Some(DocumentAction::Files)
    );
    assert_eq!(
        layout.link_at(15, 15).map(|link| link.action),
        Some(DocumentAction::Terminal)
    );
}

#[test]
fn taskbar_exposes_start_menu_and_power_actions() {
    let mut canvas = TestCanvas::new(800, 600);

    let layout = render_taskbar(
        &mut canvas,
        None,
        1 << 0,
        Some(DocumentAction::Terminal),
        true,
        true,
    );

    assert_eq!(
        layout.link_at(30, 575).map(|link| link.action),
        Some(DocumentAction::StartMenu)
    );
    assert_eq!(
        layout.link_at(710, 492).map(|link| link.action),
        Some(DocumentAction::Shutdown)
    );
    assert_eq!(
        layout.link_at(40, 322).map(|link| link.action),
        Some(DocumentAction::Terminal)
    );
    assert_eq!(
        layout.link_at(40, 497).map(|link| link.action),
        Some(DocumentAction::Shutdown)
    );
    assert_eq!(
        layout.link_at(40, 526).map(|link| link.action),
        Some(DocumentAction::Reboot)
    );
}

#[test]
fn taskbar_exposes_each_application_window_for_switching() {
    let mut canvas = TestCanvas::new(800, 600);
    let layout = render_taskbar(&mut canvas, None, 0, None, false, false);
    let tasks = [
        DocumentAction::Terminal,
        DocumentAction::Doom,
        DocumentAction::Files,
        DocumentAction::Editor,
        DocumentAction::Settings,
        DocumentAction::Memory,
    ];

    for (index, action) in tasks.into_iter().enumerate() {
        assert_eq!(
            layout
                .link_at(111 + index * 42, 580)
                .map(|link| link.action),
            Some(action)
        );
    }
}

#[test]
fn hover_regions_highlight_without_becoming_clickable_links() {
    let mut layout = DocumentLayout::default();
    let hover_index = layout.add_hover_region(0, 10, 20, 30, 12);

    assert_eq!(layout.pointer_target_at(12, 24), Some(hover_index));
    assert_eq!(layout.link_at(12, 24), None);
    assert_eq!(
        layout.focus_bounds(hover_index),
        Some(Rect::new(10, 20, 30, 12))
    );
}

#[test]
fn start_button_has_a_clear_outline() {
    let mut canvas = TestCanvas::new(800, 600);
    render_taskbar(&mut canvas, None, 0, None, false, false);

    let button_x = 8;
    let button_y = 600 - 40 + 4;
    assert_eq!(
        canvas.get_pixel(button_x + 40, button_y),
        Color::rgb(75, 89, 107)
    );
    assert_eq!(
        canvas.get_pixel(button_x + 40, button_y + 1),
        Color::rgb(101, 116, 137)
    );
}

#[test]
fn start_menu_uses_clean_sprites_without_icon_slot_text() {
    let mut canvas = TestCanvas::new(800, 600);
    render_taskbar(&mut canvas, None, 0, None, true, false);

    let actions = [
        DocumentAction::Terminal,
        DocumentAction::Files,
        DocumentAction::Editor,
        DocumentAction::Settings,
        DocumentAction::Memory,
        DocumentAction::Doom,
    ];
    let menu_background = Color::rgb(31, 38, 49);
    let icon_x = 22;
    let first_icon_y = 313;
    for (index, action) in actions.iter().enumerate() {
        let mut expected = TestCanvas::new(20, 20);
        expected.fill_rect(0, 0, 20, 20, menu_background);
        super::icons::draw_action_icon(&mut expected, 0, 0, 20, *action);
        let icon_y = first_icon_y + index * 27;

        for y in 0..20 {
            for x in 0..20 {
                assert_eq!(
                    canvas.get_pixel(icon_x + x, icon_y + y),
                    expected.get_pixel(x, y),
                    "unexpected pixels in {action:?} Start icon at ({x}, {y})"
                );
            }
        }
    }
}

#[test]
fn start_menu_power_actions_use_power_and_refresh_symbols() {
    let mut canvas = TestCanvas::new(800, 600);
    render_taskbar(&mut canvas, None, 0, None, true, false);

    let menu_background = Color::rgb(31, 38, 49);
    let icon_x = 22;
    let shutdown_y = 488;
    let restart_y = 516;

    assert!((0..20).any(|y| {
        (0..20).any(|x| canvas.get_pixel(icon_x + x, shutdown_y + y) != menu_background)
    }));
    assert!((0..20).any(|y| {
        (0..20).any(|x| canvas.get_pixel(icon_x + x, restart_y + y) != menu_background)
    }));
    assert!((0..20).any(|y| {
        (0..20).any(|x| {
            canvas.get_pixel(icon_x + x, shutdown_y + y)
                != canvas.get_pixel(icon_x + x, restart_y + y)
        })
    }));
}

#[test]
fn taskbar_status_shows_system_summary_without_a_power_button() {
    let mut canvas = TestCanvas::new(800, 600);

    let layout = render_taskbar_with_status(
        &mut canvas,
        None,
        0,
        None,
        false,
        false,
        Some(27),
        Some(64 * 1024 * 1024),
        128 * 1024 * 1024,
        12_300,
    );

    assert_eq!(layout.link_at(775, 575), None);
    assert_eq!(canvas.get_pixel(464, 569), BORDER);
    assert!(canvas.pixels.contains(&MUTED));
    for y in 564..596 {
        for x in 758..792 {
            assert_eq!(canvas.get_pixel(x, y), Color::rgb(24, 30, 40));
        }
    }
}

#[test]
fn taskbar_status_damage_redraw_matches_a_full_update() {
    let mut partial = TestCanvas::new(800, 600);
    render_taskbar_with_status(
        &mut partial,
        None,
        0,
        None,
        false,
        false,
        Some(10),
        Some(32 * 1024 * 1024),
        128 * 1024 * 1024,
        1_000,
    );
    let damage = taskbar_status_damage(800, 600);
    assert_eq!(damage, Rect::new(464, 560, 336, 40));

    let mut expected = TestCanvas::new(800, 600);
    render_taskbar_with_status(
        &mut expected,
        None,
        0,
        None,
        false,
        false,
        Some(75),
        Some(96 * 1024 * 1024),
        128 * 1024 * 1024,
        3_000,
    );
    {
        let mut clipped = ClippedCanvas::new(&mut partial, damage);
        render_taskbar_with_status(
            &mut clipped,
            None,
            0,
            None,
            false,
            false,
            Some(75),
            Some(96 * 1024 * 1024),
            128 * 1024 * 1024,
            3_000,
        );
    }

    assert_eq!(partial.pixels, expected.pixels);
}

#[test]
fn taskbar_terminal_icon_is_centered_vertically_in_its_button() {
    let mut canvas = TestCanvas::new(800, 600);
    let bar_y = 600 - 40;
    let icon_colors = [
        Color::rgb(139, 154, 165),
        Color::rgb(34, 46, 57),
        Color::rgb(210, 221, 231),
        Color::rgb(171, 183, 189),
        Color::rgb(150, 164, 173),
    ];

    render_taskbar(
        &mut canvas,
        None,
        0,
        Some(DocumentAction::Terminal),
        false,
        false,
    );

    let icon_rows = (0..canvas.height)
        .filter(|y| (0..canvas.width).any(|x| icon_colors.contains(&canvas.get_pixel(x, *y))));
    let min_y = icon_rows.clone().min().unwrap();
    let max_y = icon_rows.max().unwrap();
    let button_center = bar_y + 20;

    assert!((min_y + max_y).abs_diff(button_center * 2) <= 1);
}

#[test]
fn desktop_launcher_has_clickable_app_tiles_and_dock() {
    let mut canvas = TestCanvas::new(800, 600);

    let layout = render_desktop(&mut canvas, None);

    assert_eq!(layout.link_count(), 6);
    assert_eq!(
        layout.link_at(190, 340).map(|link| link.action),
        Some(DocumentAction::Doom)
    );
    assert_ne!(canvas.get_pixel(92, 78), BACKGROUND);
}

#[test]
fn desktop_doom_icon_uses_the_game_sprite_at_each_supported_size() {
    for size in [40, 56, 72] {
        let mut canvas = TestCanvas::new(160, 160);
        let (x, y) = (32, 32);
        let sprite_size = size - 20;
        let sprite_offset = (size - sprite_size) / 2;
        let mut expected = TestCanvas::new(sprite_size, sprite_size);
        expected.fill_rect(0, 0, sprite_size, sprite_size, Color::rgb(28, 36, 49));
        super::icons::draw_action_icon(&mut expected, 0, 0, sprite_size, DocumentAction::Doom);

        super::desktop::draw_app_icon(&mut canvas, x, y, size, DocumentAction::Doom);

        for pixel_y in 0..sprite_size {
            for pixel_x in 0..sprite_size {
                assert_eq!(
                    canvas.get_pixel(x + sprite_offset + pixel_x, y + sprite_offset + pixel_y),
                    expected.get_pixel(pixel_x, pixel_y),
                    "unexpected Doom sprite pixels for icon size {size}"
                );
            }
        }
    }
}

#[test]
fn settings_icon_is_a_gear_sprite_with_a_hollow_center() {
    let mut canvas = TestCanvas::new(32, 32);
    super::icons::draw_icon(&mut canvas, 0, 0, 32, super::icons::Icon::Settings);

    let gear = Color::rgb(190, 204, 218);
    assert_eq!(canvas.get_pixel(16, 16), BACKGROUND);
    assert!(canvas.pixels.iter().filter(|pixel| **pixel == gear).count() > 100);
}

#[test]
fn built_in_icons_are_multi_resolution_ico_assets() {
    let icons = [
        super::icons::Icon::Start,
        super::icons::Icon::Terminal,
        super::icons::Icon::Files,
        super::icons::Icon::Editor,
        super::icons::Icon::Settings,
        super::icons::Icon::System,
        super::icons::Icon::Game,
        super::icons::Icon::Power,
        super::icons::Icon::Restart,
    ];

    for icon in icons {
        let data = icon.data();
        assert!(super::ico::entry_count(data).unwrap() >= 3);
        let available_sizes = [16, 24, 32, 48, 64, 128];
        let mut selected_sizes = [false; 6];
        for size in available_sizes {
            let frame = super::ico::best_frame(data, size).unwrap();
            let (width, height) = frame.dimensions();
            assert_eq!(width, height);
            let selected = available_sizes
                .iter()
                .position(|candidate| *candidate == width);
            assert!(selected.is_some());
            selected_sizes[selected.unwrap()] = true;
        }
        assert!(selected_sizes.iter().filter(|selected| **selected).count() >= 3);
    }
}

#[test]
fn memory_app_icon_keeps_chip_pins_inside_its_bounds() {
    let mut canvas = TestCanvas::new(128, 160);
    let (x, y, size) = (24, 32, 72);

    super::desktop::draw_app_icon(&mut canvas, x, y, size, DocumentAction::Memory);

    for pixel_y in 0..canvas.height {
        for pixel_x in 0..canvas.width {
            let inside_icon = (x..x + size).contains(&pixel_x) && (y..y + size).contains(&pixel_y);
            assert!(
                inside_icon || canvas.get_pixel(pixel_x, pixel_y) == BACKGROUND,
                "memory icon drew outside its bounds at ({pixel_x}, {pixel_y})"
            );
        }
    }
}

#[test]
fn desktop_uses_a_dark_gradient_without_a_top_title_bar() {
    let mut canvas = TestCanvas::new(800, 600);
    render_desktop(&mut canvas, None);

    assert_eq!(canvas.get_pixel(0, 0), Color::rgb(10, 14, 23));
    assert_eq!(canvas.get_pixel(799, 0), Color::rgb(22, 30, 43));
}

#[test]
fn compact_desktop_keeps_all_app_tiles_inside_the_screen() {
    let mut canvas = TestCanvas::new(320, 200);

    let layout = render_desktop(&mut canvas, None);

    assert_eq!(layout.link_count(), 6);
    assert_eq!(
        layout.link_at(82, 142).map(|link| link.action),
        Some(DocumentAction::Doom)
    );
    assert_eq!(layout.link_at(160, 180), None);
}

#[test]
fn short_desktop_omits_dock_when_tiles_would_overlap_it() {
    let mut canvas = TestCanvas::new(320, 400);

    let layout = render_desktop(&mut canvas, None);

    assert_eq!(layout.link_count(), 6);
}
