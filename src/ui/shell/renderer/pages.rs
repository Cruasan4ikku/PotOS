use super::*;
use os_kernel::graphics::{
    ACCENT, Canvas, Color, FILE_ICON_MID, LINK, MUTED, TEXT, draw_text, fill_rounded_rect,
};

const FILE_TOOL_COLOR: Color = FILE_ICON_MID;

pub(super) fn render_allocation(
    display: &mut Option<Console<'_>>,
    navigation: &mut Navigation,
    frame: u64,
    summary: MemorySummary,
    hhdm_offset: u64,
) {
    navigation.page = Page::Allocation(frame);
    navigation.focused_link = None;
    render_page(display, navigation, summary, hhdm_offset);
}

pub(super) fn render_error(
    display: &mut Option<Console<'_>>,
    navigation: &mut Navigation,
    title: &'static str,
    message: &'static str,
    summary: MemorySummary,
    hhdm_offset: u64,
) {
    navigation.page = Page::Error(title, message);
    navigation.focused_link = None;
    render_page(display, navigation, summary, hhdm_offset);
}

pub fn render_page(
    display: &mut Option<Console<'_>>,
    navigation: &mut Navigation,
    summary: MemorySummary,
    hhdm_offset: u64,
) {
    render_page_region(display, navigation, summary, hhdm_offset, None);
}

pub fn render_page_region(
    display: &mut Option<Console<'_>>,
    navigation: &mut Navigation,
    summary: MemorySummary,
    hhdm_offset: u64,
    dirty: Option<graphics::Rect>,
) {
    let Some(canvas) = display.as_mut() else {
        navigation.links = DocumentLayout::default();
        return;
    };
    let present_bounds =
        dirty.unwrap_or_else(|| graphics::Rect::new(0, 0, canvas.width(), canvas.height()));
    navigation.cursor.hide(canvas);
    let links = if let Some(bounds) = dirty {
        let mut clipped = graphics::ClippedCanvas::new(canvas, bounds);
        render_page_contents(&mut clipped, navigation, summary, hhdm_offset)
    } else {
        render_page_contents(canvas, navigation, summary, hhdm_offset)
    };
    navigation.links = links;
    navigation.cursor.show(canvas);
    canvas.present_rect(present_bounds);
    present_cursor(canvas, &navigation.cursor);
}

pub fn render_page_regions(
    display: &mut Option<Console<'_>>,
    navigation: &mut Navigation,
    summary: MemorySummary,
    hhdm_offset: u64,
    dirty_regions: &[Option<graphics::Rect>],
) {
    let Some(canvas) = display.as_mut() else {
        navigation.links = DocumentLayout::default();
        return;
    };
    if dirty_regions.iter().all(Option::is_none) {
        return;
    }

    navigation.cursor.hide(canvas);
    let mut links = navigation.links;
    for bounds in dirty_regions.iter().flatten() {
        let mut clipped = graphics::ClippedCanvas::new(canvas, *bounds);
        links = render_page_contents(&mut clipped, navigation, summary, hhdm_offset);
    }
    navigation.links = links;
    navigation.cursor.show(canvas);
    for bounds in dirty_regions.iter().flatten() {
        canvas.present_rect(*bounds);
    }
    present_cursor(canvas, &navigation.cursor);
}

fn present_cursor(canvas: &mut Console<'_>, cursor: &graphics::Cursor) {
    if cursor.bounds().is_some() {
        let (x, y) = cursor.position();
        canvas.draw_pointer_overlay(x, y);
    }
}

fn render_page_contents(
    canvas: &mut impl graphics::Canvas,
    navigation: &Navigation,
    summary: MemorySummary,
    hhdm_offset: u64,
) -> DocumentLayout {
    let mut links = graphics::render_desktop(
        canvas,
        navigation
            .active_task
            .is_none()
            .then_some(navigation.focused_link)
            .flatten(),
    );
    let mut active_bounds = None;
    if navigation.active_task.is_some() && !matches!(navigation.page, Page::Home) {
        for task in navigation.window_order.iter().flatten().copied() {
            if navigation.is_minimized(task) || Some(task) == navigation.active_task {
                continue;
            }
            let bounds = navigation.window_bounds(task, canvas.width(), canvas.height());
            links.append(render_inactive_task(
                canvas,
                navigation,
                summary,
                hhdm_offset,
                task,
                bounds,
            ));
        }
        active_bounds = navigation
            .active_task
            .map(|task| navigation.window_bounds(task, canvas.width(), canvas.height()));
    }

    let local_focus = navigation
        .focused_link
        .map(|index| index.saturating_sub(links.link_count()));
    let active_links = if matches!(navigation.page, Page::Home) {
        DocumentLayout::default()
    } else {
        let Some(bounds) = active_bounds else {
            return links;
        };
        match navigation.page {
            Page::Home => unreachable!(),
            Page::Memory => {
                let nodes = [
                    Node::Heading("Physical memory"),
                    Node::Metric {
                        label: "Usable memory",
                        value: summary.allocatable_bytes / (1024 * 1024),
                        format: NumberFormat::Decimal,
                        unit: "MiB",
                    },
                    Node::Metric {
                        label: "Usable regions",
                        value: summary.usable_regions as u64,
                        format: NumberFormat::Decimal,
                        unit: "regions",
                    },
                    Node::Metric {
                        label: "HHDM offset",
                        value: hhdm_offset,
                        format: NumberFormat::Hexadecimal,
                        unit: "",
                    },
                    Node::Rule,
                    Node::Link {
                        label: "Return home",
                        action: DocumentAction::Home,
                    },
                    Node::Link {
                        label: "Open the command reference",
                        action: DocumentAction::Help,
                    },
                ];
                display_document(canvas, "PotOS/0.3.0 Memory", &nodes, local_focus, bounds)
            }
            Page::Help => display_document(
                canvas,
                "PotOS/0.3.0 Commands",
                &HELP_NODES,
                local_focus,
                bounds,
            ),
            Page::Editor => super::super::editor::render(canvas, navigation, local_focus, bounds),
            Page::Settings => {
                super::super::settings::render(canvas, navigation, local_focus, bounds, summary)
            }
            Page::Files => render_file_manager(canvas, navigation, local_focus, bounds),
            Page::IconPreview => render_icon_preview(canvas, navigation, local_focus, bounds),
            Page::Allocation(frame) => {
                let nodes = [
                    Node::Heading("Physical frame allocated"),
                    Node::Metric {
                        label: "Physical address",
                        value: frame,
                        format: NumberFormat::Hexadecimal,
                        unit: "",
                    },
                    Node::Paragraph(
                        "The frame was accessed through the HHDM, tested, and cleared.",
                    ),
                    Node::Link {
                        label: "Open the memory report",
                        action: DocumentAction::Memory,
                    },
                ];
                display_document(
                    canvas,
                    "PotOS/0.3.0 Allocation",
                    &nodes,
                    local_focus,
                    bounds,
                )
            }
            Page::Error(title, message) => {
                let nodes = [Node::Heading(title), Node::Paragraph(message)];
                display_document(canvas, "PotOS/0.3.0 Error", &nodes, None, bounds)
            }
        }
    };
    links.append(active_links);
    graphics::render_command_line(
        canvas,
        &navigation.console_input[..navigation.console_input_length],
        navigation.console_open,
    );
    let focused_action = navigation
        .focused_link
        .and_then(|index| navigation.link_action(index));
    links.append(graphics::render_taskbar_with_status(
        canvas,
        focused_action,
        navigation.task_mask,
        navigation.active_task,
        navigation.start_menu_open,
        navigation.power_menu_open,
        navigation.cpu_usage_percent,
        navigation.used_memory_bytes,
        summary.allocatable_bytes,
        crate::arch::x86_64::timer_ticks(),
    ));
    links
}

fn display_document(
    canvas: &mut impl graphics::Canvas,
    title: &str,
    nodes: &[Node<'_>],
    focused_link: Option<usize>,
    bounds: graphics::Rect,
) -> DocumentLayout {
    graphics::render_window_custom_at(canvas, title, focused_link, bounds, |view| {
        graphics::render_document_with_focus(view, &Document { title, nodes }, focused_link)
    })
}

fn render_inactive_task(
    canvas: &mut impl graphics::Canvas,
    navigation: &Navigation,
    summary: MemorySummary,
    hhdm_offset: u64,
    task: DocumentAction,
    bounds: graphics::Rect,
) -> DocumentLayout {
    match task {
        DocumentAction::Terminal | DocumentAction::Help => {
            display_document(canvas, "PotOS/0.3.0 Commands", &HELP_NODES, None, bounds)
        }
        DocumentAction::Files => render_file_manager(canvas, navigation, None, bounds),
        DocumentAction::Editor => super::super::editor::render(canvas, navigation, None, bounds),
        DocumentAction::Settings => {
            super::super::settings::render(canvas, navigation, None, bounds, summary)
        }
        DocumentAction::Memory => {
            let nodes = [
                Node::Heading("Physical memory"),
                Node::Metric {
                    label: "Usable memory",
                    value: summary.allocatable_bytes / (1024 * 1024),
                    format: NumberFormat::Decimal,
                    unit: "MiB",
                },
                Node::Metric {
                    label: "Usable regions",
                    value: summary.usable_regions as u64,
                    format: NumberFormat::Decimal,
                    unit: "regions",
                },
                Node::Metric {
                    label: "HHDM offset",
                    value: hhdm_offset,
                    format: NumberFormat::Hexadecimal,
                    unit: "",
                },
                Node::Rule,
                Node::Link {
                    label: "Return home",
                    action: DocumentAction::Home,
                },
            ];
            display_document(canvas, "PotOS/0.3.0 Memory", &nodes, None, bounds)
        }
        _ => DocumentLayout::default(),
    }
}

fn render_file_manager(
    canvas: &mut impl graphics::Canvas,
    navigation: &Navigation,
    focused_link: Option<usize>,
    bounds: graphics::Rect,
) -> DocumentLayout {
    graphics::render_window_custom_at(canvas, "Files", focused_link, bounds, |view| {
        let width = view.width();
        let height = view.height();
        let sidebar_width = 144.min(width / 3);
        let main_x = sidebar_width + 20;
        let right = width.saturating_sub(16);
        let mut layout = DocumentLayout::default();

        view.fill_rect(0, 0, width, height, Color::rgb(10, 15, 20));
        view.fill_rect(0, 0, width, 36, Color::rgb(22, 29, 39));
        view.fill_rect(0, 35, width, 1, Color::rgb(46, 56, 70));
        draw_tab(
            view,
            8,
            4,
            92,
            "This PC",
            !navigation.file_manager_disk_view,
            focused_link == Some(layout.link_count()),
            graphics::FileIcon::ThisPc,
        );
        layout.add_link(DocumentAction::FileManagerThisPc, 8, 4, 92, 29);
        draw_tab(
            view,
            104,
            4,
            174,
            "Disk 0",
            navigation.file_manager_disk_view,
            focused_link == Some(layout.link_count()),
            graphics::FileIcon::Disk,
        );
        layout.add_link(DocumentAction::FileManagerRoot, 104, 4, 174, 29);
        if navigation.file_manager_disk_view {
            fill_rounded_rect(
                view,
                284,
                4,
                32,
                29,
                5,
                if focused_link == Some(layout.link_count()) {
                    Color::rgb(45, 63, 84)
                } else {
                    Color::rgb(19, 26, 35)
                },
                u8::MAX,
            );
            graphics::draw_file_icon(view, 292, 10, 16, graphics::FileIcon::Plus);
            layout.add_link(DocumentAction::FileManagerNewFile, 284, 4, 32, 29);
        }

        view.fill_rect(
            0,
            36,
            sidebar_width,
            height.saturating_sub(36),
            Color::rgb(24, 33, 46),
        );
        view.fill_rect(
            sidebar_width - 1,
            36,
            1,
            height.saturating_sub(36),
            Color::rgb(43, 53, 67),
        );
        draw_text(
            view,
            14,
            51,
            "SHORTCUTS",
            MUTED,
            1,
            sidebar_width.saturating_sub(8),
        );
        view.fill_rect(
            12,
            72,
            sidebar_width.saturating_sub(24),
            1,
            Color::rgb(49, 60, 75),
        );

        for (index, label) in ["Home", "Desktop", "Bin", "Disk 0", "Documents"]
            .into_iter()
            .enumerate()
        {
            let y = 84 + index * 30;
            let enabled = index == 0 || index == 3;
            let active = (index == 0 && !navigation.file_manager_disk_view)
                || (index == 3 && navigation.file_manager_disk_view);
            let hovered = if enabled {
                focused_link == Some(layout.link_count())
            } else {
                let slot = match index {
                    1 => 0,
                    2 => 1,
                    _ => 2,
                };
                let hover_index = layout.add_hover_region(
                    slot,
                    8,
                    y.saturating_sub(5),
                    sidebar_width.saturating_sub(16),
                    25,
                );
                focused_link == Some(hover_index)
            };
            if hovered || active {
                fill_rounded_rect(
                    view,
                    8,
                    y.saturating_sub(5),
                    sidebar_width.saturating_sub(16),
                    25,
                    4,
                    Color::rgb(39, 54, 72),
                    u8::MAX,
                );
            }
            graphics::draw_file_icon(
                view,
                14,
                y + 1,
                16,
                match index {
                    0 => graphics::FileIcon::Home,
                    1 => graphics::FileIcon::Desktop,
                    2 => graphics::FileIcon::Trash,
                    3 => graphics::FileIcon::Disk,
                    _ => graphics::FileIcon::Documents,
                },
            );
            draw_text(
                view,
                38,
                y,
                label,
                FILE_TOOL_COLOR,
                1,
                sidebar_width.saturating_sub(6),
            );
            if enabled {
                layout.add_link(
                    if index == 0 {
                        DocumentAction::FileManagerThisPc
                    } else {
                        DocumentAction::FileManagerRoot
                    },
                    8,
                    y.saturating_sub(5),
                    sidebar_width.saturating_sub(16),
                    25,
                );
            }
        }

        if !navigation.file_manager_disk_view {
            let disk_x = main_x;
            let disk_y = 53;
            let disk_width = 278.min(right.saturating_sub(disk_x));
            let disk_hovered = focused_link == Some(layout.link_count());
            fill_rounded_rect(
                view,
                disk_x,
                disk_y,
                disk_width,
                88,
                9,
                if disk_hovered {
                    Color::rgb(108, 143, 181)
                } else {
                    Color::rgb(70, 88, 112)
                },
                u8::MAX,
            );
            fill_rounded_rect(
                view,
                disk_x + 1,
                disk_y + 1,
                disk_width.saturating_sub(2),
                86,
                8,
                Color::rgb(28, 38, 52),
                u8::MAX,
            );
            graphics::draw_file_icon(view, disk_x + 15, disk_y + 22, 32, graphics::FileIcon::Disk);
            let used_mb = navigation.disk_used_bytes.div_ceil(1_000_000);
            let total_mb = navigation.disk_capacity_bytes / 1_000_000;
            let mut used = [0; 20];
            let mut total = [0; 20];
            let used_length = write_decimal(used_mb, &mut used);
            let total_length = write_decimal(total_mb, &mut total);
            let mut title = [0; 64];
            let prefix = b"Disk 0 (";
            title[..prefix.len()].copy_from_slice(prefix);
            let mut title_length = prefix.len();
            title[title_length..title_length + used_length].copy_from_slice(&used[..used_length]);
            title_length += used_length;
            title[title_length] = b'/';
            title_length += 1;
            title[title_length..title_length + total_length]
                .copy_from_slice(&total[..total_length]);
            title_length += total_length;
            let suffix = b" MB)";
            title[title_length..title_length + suffix.len()].copy_from_slice(suffix);
            title_length += suffix.len();
            draw_text(
                view,
                disk_x + 56,
                disk_y + 17,
                core::str::from_utf8(&title[..title_length]).unwrap_or("Disk 0"),
                TEXT,
                1,
                right,
            );
            draw_text(
                view,
                disk_x + 56,
                disk_y + 39,
                "FAT16 storage",
                MUTED,
                1,
                right,
            );
            let bar_x = disk_x + 56;
            let bar_y = disk_y + 72;
            let bar_width = disk_width.saturating_sub(72);
            view.fill_rect(bar_x, bar_y, bar_width, 4, Color::rgb(53, 66, 83));
            if navigation.disk_capacity_bytes != 0 && navigation.disk_used_bytes != 0 {
                let used_width = (navigation.disk_used_bytes.saturating_mul(bar_width as u64)
                    / navigation.disk_capacity_bytes)
                    .max(1)
                    .min(bar_width as u64) as usize;
                view.fill_rect(bar_x, bar_y, used_width, 4, Color::rgb(105, 161, 216));
            }
            layout.add_link(
                DocumentAction::FileManagerRoot,
                disk_x,
                disk_y,
                disk_width,
                88,
            );

            draw_text(
                view,
                main_x,
                153,
                if navigation.disk_capacity_bytes == 0 {
                    "No volumes mounted."
                } else {
                    "1 volume mounted | FAT16 | 8.3 names | no journaling"
                },
                MUTED,
                1,
                right,
            );
        } else {
            let mut path_label = [0; 72];
            let prefix = b"Path: /";
            path_label[..prefix.len()].copy_from_slice(prefix);
            let directory = &navigation.file_directory[..navigation.file_directory_length];
            path_label[prefix.len()..prefix.len() + directory.len()].copy_from_slice(directory);
            draw_text(
                view,
                main_x,
                53,
                core::str::from_utf8(&path_label[..prefix.len() + directory.len()])
                    .unwrap_or("Path: /"),
                ACCENT,
                2,
                right,
            );

            let toolbar_y = 93;
            draw_tool_action(
                view,
                &mut layout,
                focused_link,
                main_x,
                toolbar_y,
                "Up",
                DocumentAction::FileManagerParent,
                76,
                0,
                right,
            );
            draw_tool_action(
                view,
                &mut layout,
                focused_link,
                main_x + 78,
                toolbar_y,
                "Refresh",
                DocumentAction::FileManagerRefresh,
                94,
                1,
                right,
            );
            draw_tool_action(
                view,
                &mut layout,
                focused_link,
                main_x + 176,
                toolbar_y,
                "Create file",
                DocumentAction::FileManagerNewFile,
                108,
                2,
                right,
            );
            draw_tool_action(
                view,
                &mut layout,
                focused_link,
                main_x + 288,
                toolbar_y,
                "Rename",
                DocumentAction::FileManagerRename,
                86,
                3,
                right,
            );
            draw_tool_action(
                view,
                &mut layout,
                focused_link,
                main_x + 378,
                toolbar_y,
                "Delete",
                DocumentAction::FileManagerDelete,
                82,
                4,
                right,
            );

            if let Some(status) = navigation.file_manager_status {
                draw_text(view, main_x, 121, status, MUTED, 1, right);
            }
            let extension_x = right.saturating_sub(204);
            draw_text(view, main_x + 4, 141, "Name", MUTED, 1, right);
            draw_text(view, extension_x, 141, "Extension", MUTED, 1, right);
            draw_text(
                view,
                right.saturating_sub(106),
                141,
                "Size",
                MUTED,
                1,
                right,
            );
            view.fill_rect(
                main_x,
                160,
                right.saturating_sub(main_x),
                1,
                Color::rgb(43, 53, 67),
            );

            if navigation.file_item_count == 0 {
                draw_text(
                    view,
                    main_x + 12,
                    177,
                    "This folder is empty.",
                    MUTED,
                    1,
                    right,
                );
            }
            for (index, item) in navigation
                .file_items
                .iter()
                .take(navigation.file_item_count)
                .enumerate()
            {
                let row_y = 166 + index * 28;
                let link_index = layout.link_count();
                if navigation.selected_file == Some(index) || focused_link == Some(link_index) {
                    fill_rounded_rect(
                        view,
                        main_x,
                        row_y,
                        right.saturating_sub(main_x),
                        25,
                        4,
                        if navigation.selected_file == Some(index) {
                            Color::rgb(38, 59, 82)
                        } else {
                            Color::rgb(25, 38, 54)
                        },
                        u8::MAX,
                    );
                }
                if let Some(icon) = navigation
                    .file_icon_pixels
                    .get(index)
                    .filter(|icon| icon.is_valid)
                {
                    draw_cached_file_icon(view, main_x + 5, row_y + 4, icon);
                } else {
                    let icon = if item.is_directory {
                        graphics::FileIcon::Folder
                    } else if item.name[8..11].eq_ignore_ascii_case(b"ELF") {
                        graphics::FileIcon::Executable
                    } else if item.name[8..11].eq_ignore_ascii_case(b"TXT") {
                        graphics::FileIcon::Text
                    } else {
                        graphics::FileIcon::Generic
                    };
                    graphics::draw_file_icon(view, main_x + 5, row_y + 4, 16, icon);
                }
                let mut name = [0; 8];
                let name_length = write_base_name(&item.name, &mut name);
                let name_text = core::str::from_utf8(&name[..name_length]).unwrap_or("?");
                draw_text(
                    view,
                    main_x + 29,
                    row_y + 5,
                    name_text,
                    TEXT,
                    1,
                    extension_x.saturating_sub(12),
                );
                let mut extension = [0; 4];
                let extension_length = write_extension(&item.name, &mut extension);
                let extension_text = if item.is_directory || extension_length == 0 {
                    "-"
                } else {
                    core::str::from_utf8(&extension[..extension_length]).unwrap_or("-")
                };
                draw_text(
                    view,
                    extension_x,
                    row_y + 5,
                    extension_text,
                    MUTED,
                    1,
                    right,
                );
                if !item.is_directory {
                    let mut size = [0; 24];
                    let size_length = write_file_size(item.size, &mut size);
                    draw_text(
                        view,
                        right.saturating_sub(106),
                        row_y + 5,
                        core::str::from_utf8(&size[..size_length]).unwrap_or(""),
                        MUTED,
                        1,
                        right,
                    );
                }
                layout.add_link(
                    DocumentAction::FileManagerItem(index as u8),
                    main_x,
                    row_y,
                    right.saturating_sub(main_x),
                    25,
                );
            }

            if navigation.file_page_offset > 0 {
                let y = height.saturating_sub(28);
                if focused_link == Some(layout.link_count()) {
                    fill_rounded_rect(
                        view,
                        main_x.saturating_sub(4),
                        y.saturating_sub(3),
                        76,
                        20,
                        4,
                        Color::rgb(35, 51, 70),
                        u8::MAX,
                    );
                }
                draw_text(view, main_x, y, "Previous", LINK, 1, right);
                layout.add_link(
                    DocumentAction::FileManagerPrevious,
                    main_x.saturating_sub(4),
                    y.saturating_sub(3),
                    76,
                    20,
                );
            }
            if navigation.file_page_offset + navigation.file_item_count
                < navigation.file_total_count
            {
                let x = main_x + 92;
                let y = height.saturating_sub(28);
                if focused_link == Some(layout.link_count()) {
                    fill_rounded_rect(
                        view,
                        x.saturating_sub(4),
                        y.saturating_sub(3),
                        58,
                        20,
                        4,
                        Color::rgb(35, 51, 70),
                        u8::MAX,
                    );
                }
                draw_text(view, x, y, "Next", LINK, 1, right);
                layout.add_link(
                    DocumentAction::FileManagerNext,
                    x.saturating_sub(4),
                    y.saturating_sub(3),
                    58,
                    20,
                );
            }
        }
        layout
    })
}

fn draw_tab(
    canvas: &mut impl graphics::Canvas,
    x: usize,
    y: usize,
    width: usize,
    label: &str,
    active: bool,
    hovered: bool,
    icon: graphics::FileIcon,
) {
    fill_rounded_rect(
        canvas,
        x,
        y,
        width,
        29,
        5,
        if hovered {
            Color::rgb(49, 67, 89)
        } else if active {
            Color::rgb(34, 45, 59)
        } else {
            Color::rgb(19, 26, 35)
        },
        u8::MAX,
    );
    graphics::draw_file_icon(canvas, x + 8, y + 6, 16, icon);
    draw_text(
        canvas,
        x + 30,
        y + 8,
        label,
        TEXT,
        1,
        canvas.width().saturating_sub(12),
    );
}

fn draw_cached_file_icon(
    canvas: &mut impl graphics::Canvas,
    x: usize,
    y: usize,
    icon: &super::super::state::FileIconPixels,
) {
    for row in 0..16 {
        for column in 0..16 {
            let index = row * 16 + column;
            if icon.visible[index] {
                canvas.put_pixel(x + column, y + row, icon.colors[index]);
            }
        }
    }
}

fn draw_tool_action(
    canvas: &mut impl graphics::Canvas,
    layout: &mut DocumentLayout,
    focused_link: Option<usize>,
    x: usize,
    y: usize,
    label: &str,
    action: DocumentAction,
    width: usize,
    icon: usize,
    right: usize,
) {
    let index = layout.link_count();
    if focused_link == Some(index) {
        fill_rounded_rect(
            canvas,
            x,
            y.saturating_sub(3),
            width,
            25,
            4,
            Color::rgb(35, 51, 70),
            u8::MAX,
        );
    }
    draw_tool_icon(canvas, x + 3, y + 3, icon);
    draw_text(canvas, x + 23, y, label, FILE_TOOL_COLOR, 1, right);
    layout.add_link(action, x, y.saturating_sub(3), width, 25);
}

fn draw_tool_icon(canvas: &mut impl graphics::Canvas, x: usize, y: usize, kind: usize) {
    let icon = match kind {
        0 => graphics::FileIcon::Up,
        1 => graphics::FileIcon::Refresh,
        2 => graphics::FileIcon::CreateFile,
        3 => graphics::FileIcon::Rename,
        _ => graphics::FileIcon::Trash,
    };
    graphics::draw_file_icon(canvas, x, y, 16, icon);
}

fn write_file_size(size: u32, output: &mut [u8]) -> usize {
    let size = u64::from(size);
    let (value, suffix) = if size < 1024 {
        (size, b" B".as_slice())
    } else {
        (size / 1024, b" KB".as_slice())
    };
    let digits = write_decimal(value, output);
    output[digits..digits + suffix.len()].copy_from_slice(suffix);
    digits + suffix.len()
}

fn render_icon_preview(
    canvas: &mut impl graphics::Canvas,
    navigation: &Navigation,
    focused_link: Option<usize>,
    bounds: graphics::Rect,
) -> DocumentLayout {
    let mut title_buffer = [0; 80];
    let prefix = b"Icon preview: ";
    title_buffer[..prefix.len()].copy_from_slice(prefix);
    let path = &navigation.preview_path[..navigation.preview_path_length];
    let title_length = prefix.len() + path.len();
    title_buffer[prefix.len()..title_length].copy_from_slice(path);
    let heading = core::str::from_utf8(&title_buffer[..title_length]).unwrap_or("Icon preview");
    let nodes = [
        Node::Heading(heading),
        Node::Paragraph(if navigation.preview_icon_valid {
            "ICO preview (128 px). Use the link below to return to the directory."
        } else {
            "This file is not a supported ICO image."
        }),
        Node::Link {
            label: "Back to file manager",
            action: DocumentAction::FileManagerBack,
        },
    ];
    let layout = display_document(canvas, "Icon Preview", &nodes, focused_link, bounds);
    if navigation.preview_icon_valid
        && graphics::draw_ico(
            canvas,
            bounds
                .x
                .saturating_add(bounds.width.saturating_sub(128) / 2),
            bounds.y.saturating_add(180),
            128,
            &navigation.preview_icon,
        )
        .is_err()
    {
        serial::write_str("Files: ICO preview rendering failed\r\n");
    }
    layout
}

fn write_base_name(name: &[u8; 11], output: &mut [u8]) -> usize {
    let base_length = name[..8].iter().position(|byte| *byte == b' ').unwrap_or(8);
    output[..base_length].copy_from_slice(&name[..base_length]);
    base_length
}

fn write_extension(name: &[u8; 11], output: &mut [u8]) -> usize {
    let extension_length = name[8..].iter().position(|byte| *byte == b' ').unwrap_or(3);
    if extension_length == 0 {
        return 0;
    }
    output[0] = b'.';
    output[1..extension_length + 1].copy_from_slice(&name[8..8 + extension_length]);
    extension_length + 1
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
