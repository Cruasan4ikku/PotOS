use super::icons::{Icon, draw_action_icon, draw_icon};
use super::*;

const TASKBAR_HEIGHT: usize = 40;
const BAR_BUTTON: Color = Color::rgb(38, 47, 62);
const BAR_HOVER: Color = Color::rgb(53, 68, 89);
const START_BUTTON_BORDER: Color = Color::rgb(75, 89, 107);
const START_BUTTON_FOCUS_BORDER: Color = Color::rgb(112, 137, 168);
const TASK_ICONS: [(DocumentAction, u8); 6] = [
    (DocumentAction::Terminal, 0),
    (DocumentAction::Doom, 0),
    (DocumentAction::Files, 1 << 1),
    (DocumentAction::Editor, 1 << 2),
    (DocumentAction::Settings, 1 << 3),
    (DocumentAction::Memory, 1 << 4),
];

pub fn render_taskbar(
    canvas: &mut impl Canvas,
    focused_action: Option<DocumentAction>,
    task_mask: u8,
    active_task: Option<DocumentAction>,
    start_menu_open: bool,
    power_menu_open: bool,
) -> DocumentLayout {
    render_taskbar_inner(
        canvas,
        focused_action,
        task_mask,
        active_task,
        start_menu_open,
        power_menu_open,
        None,
    )
}

pub fn render_taskbar_with_status(
    canvas: &mut impl Canvas,
    focused_action: Option<DocumentAction>,
    task_mask: u8,
    active_task: Option<DocumentAction>,
    start_menu_open: bool,
    power_menu_open: bool,
    cpu_usage_percent: Option<u8>,
    used_memory_bytes: Option<u64>,
    total_memory_bytes: u64,
    uptime_ticks: u64,
) -> DocumentLayout {
    render_taskbar_inner(
        canvas,
        focused_action,
        task_mask,
        active_task,
        start_menu_open,
        power_menu_open,
        Some((
            cpu_usage_percent,
            used_memory_bytes,
            total_memory_bytes,
            uptime_ticks,
        )),
    )
}

fn render_taskbar_inner(
    canvas: &mut impl Canvas,
    focused_action: Option<DocumentAction>,
    task_mask: u8,
    active_task: Option<DocumentAction>,
    start_menu_open: bool,
    power_menu_open: bool,
    status: Option<(Option<u8>, Option<u64>, u64, u64)>,
) -> DocumentLayout {
    let mut layout = DocumentLayout::default();
    let width = canvas.width();
    let height = canvas.height();
    if width == 0 || height < 28 {
        return layout;
    }

    let bar_y = height.saturating_sub(TASKBAR_HEIGHT);
    canvas.fill_rect(0, bar_y, width, TASKBAR_HEIGHT, Color::rgb(24, 30, 40));
    canvas.fill_rect(0, bar_y, width, 1, Color::rgb(67, 79, 96));

    let start_button = (8, bar_y + 4, 80, 32);
    let emphasized = focused_action == Some(DocumentAction::StartMenu) || start_menu_open;
    fill_rounded_rect(
        canvas,
        start_button.0,
        start_button.1,
        start_button.2,
        start_button.3,
        7,
        if emphasized {
            START_BUTTON_FOCUS_BORDER
        } else {
            START_BUTTON_BORDER
        },
        u8::MAX,
    );
    fill_rounded_rect(
        canvas,
        start_button.0 + 1,
        start_button.1 + 1,
        start_button.2 - 2,
        start_button.3 - 2,
        6,
        if emphasized { BAR_HOVER } else { BAR_BUTTON },
        u8::MAX,
    );
    canvas.fill_rect(
        start_button.0 + 9,
        start_button.1 + 1,
        start_button.2 - 18,
        1,
        if emphasized {
            Color::rgb(143, 166, 194)
        } else {
            Color::rgb(101, 116, 137)
        },
    );
    draw_icon(
        canvas,
        start_button.0 + 10,
        start_button.1 + 8,
        16,
        Icon::Start,
    );
    draw_text_sized(
        canvas,
        start_button.0 + 34,
        start_button.1 + 9,
        "Start",
        TEXT,
        13,
        start_button.0 + start_button.2 - 6,
    );
    add_link(
        &mut layout,
        DocumentAction::StartMenu,
        start_button.0,
        start_button.1,
        start_button.2,
        start_button.3,
    );

    let right = width.saturating_sub(8);
    let status_width = if width >= 800 {
        320
    } else if width >= 520 {
        190
    } else {
        80
    };
    let status_x = width.saturating_sub(status_width + 16);
    let mut task_x: usize = 92;
    for (action, bit) in TASK_ICONS {
        let task_width = 38;
        if task_x.saturating_add(task_width) > status_x {
            break;
        }
        let active = active_task == Some(action);
        let hovered = focused_action == Some(action);
        if active || hovered {
            fill_rounded_rect(
                canvas,
                task_x,
                bar_y + 4,
                task_width,
                32,
                5,
                BAR_HOVER,
                u8::MAX,
            );
        }
        draw_action_icon(canvas, task_x + 7, bar_y + 8, 24, action);
        if active || (bit != 0 && task_mask & bit != 0) {
            canvas.fill_rect(task_x + 7, bar_y + 35, task_width - 14, 2, ACCENT);
        }
        add_link(&mut layout, action, task_x, bar_y + 4, task_width, 32);
        task_x += task_width + 4;
    }

    if let Some((cpu_usage_percent, used_memory_bytes, total_memory_bytes, uptime_ticks)) = status {
        if width >= 800 {
            canvas.fill_rect(status_x, bar_y + 9, 1, 22, BORDER);
            let mut x = status_x + 12;
            let baseline = bar_y + 14;
            x = draw_usage_percent(canvas, x, baseline, "CPU", cpu_usage_percent, right);
            x += 10;
            draw_text(canvas, x, baseline, "RAM", MUTED, 1, right);
            x += 30;
            x += draw_optional_small_number(
                canvas,
                x,
                baseline,
                used_memory_bytes.map(|bytes| bytes / (1024 * 1024)),
                right,
            );
            draw_text(canvas, x, baseline, "/", MUTED, 1, right);
            x += 8;
            x += draw_small_number(
                canvas,
                x,
                baseline,
                total_memory_bytes / (1024 * 1024),
                right,
            );
            draw_text(canvas, x, baseline, "M", MUTED, 1, right);
            x += 16;
            draw_uptime(canvas, x + 8, baseline, uptime_ticks, right);
        } else if width >= 520 {
            canvas.fill_rect(status_x, bar_y + 9, 1, 22, BORDER);
            let baseline = bar_y + 14;
            let x = draw_usage_percent(
                canvas,
                status_x + 8,
                baseline,
                "CPU",
                cpu_usage_percent,
                right,
            );
            let memory_percent =
                used_memory_bytes
                    .filter(|_| total_memory_bytes != 0)
                    .map(|used| {
                        ((u128::from(used) * 100 / u128::from(total_memory_bytes)).min(100)) as u8
                    });
            let _ = draw_usage_percent(canvas, x + 8, baseline, "RAM", memory_percent, right);
        } else {
            draw_uptime(canvas, status_x + 8, bar_y + 14, uptime_ticks, right);
        }
    }

    if start_menu_open {
        let menu_width = 208.min(width.saturating_sub(16));
        let menu_height = 280;
        let menu_x: usize = 8;
        let menu_y = bar_y.saturating_sub(menu_height + 8);
        fill_rounded_rect(
            canvas,
            menu_x + 3,
            menu_y + 4,
            menu_width,
            menu_height,
            12,
            SHADOW,
            150,
        );
        fill_rounded_rect(
            canvas,
            menu_x,
            menu_y,
            menu_width,
            menu_height,
            12,
            Color::rgb(31, 38, 49),
            u8::MAX,
        );
        draw_text(
            canvas,
            menu_x + 14,
            menu_y + 14,
            "APPLICATIONS",
            MUTED,
            1,
            menu_x + menu_width - 8,
        );
        let menu_items = [
            ("TERMINAL", DocumentAction::Terminal),
            ("FILES", DocumentAction::Files),
            ("EDITOR", DocumentAction::Editor),
            ("SETTINGS", DocumentAction::Settings),
            ("SYSTEM", DocumentAction::Memory),
            ("DOOM", DocumentAction::Doom),
        ];
        for (index, (label, action)) in menu_items.iter().enumerate() {
            let item_y = menu_y + 38 + index * 27;
            let is_hovered = focused_action == Some(*action);
            if is_hovered {
                fill_rounded_rect(
                    canvas,
                    menu_x + 6,
                    item_y,
                    menu_width.saturating_sub(12),
                    24,
                    5,
                    BAR_HOVER,
                    u8::MAX,
                );
            }
            draw_action_icon(canvas, menu_x + 14, item_y + 3, 20, *action);
            draw_text(
                canvas,
                menu_x + 50,
                item_y + 7,
                label,
                if is_hovered { ACCENT } else { TEXT },
                1,
                menu_x + menu_width - 8,
            );
            add_link(
                &mut layout,
                *action,
                menu_x + 6,
                item_y,
                menu_width.saturating_sub(12),
                24,
            );
        }
        canvas.fill_rect(
            menu_x + 12,
            menu_y + 205,
            menu_width.saturating_sub(24),
            1,
            BORDER,
        );
        let power_items = [
            ("SHUT DOWN", DocumentAction::Shutdown),
            ("RESTART", DocumentAction::Reboot),
        ];
        for (index, (label, action)) in power_items.iter().enumerate() {
            let item_y = menu_y + 214 + index * 28;
            let is_hovered = focused_action == Some(*action);
            if is_hovered {
                fill_rounded_rect(
                    canvas,
                    menu_x + 6,
                    item_y,
                    menu_width.saturating_sub(12),
                    24,
                    5,
                    BAR_HOVER,
                    u8::MAX,
                );
            }
            draw_action_icon(canvas, menu_x + 14, item_y + 2, 20, *action);
            draw_text(
                canvas,
                menu_x + 50,
                item_y + 7,
                label,
                if is_hovered { ACCENT } else { TEXT },
                1,
                menu_x + menu_width - 8,
            );
            add_link(
                &mut layout,
                *action,
                menu_x + 6,
                item_y,
                menu_width.saturating_sub(12),
                24,
            );
        }
    }

    if power_menu_open {
        let menu_width = 132.min(width.saturating_sub(16));
        let menu_height = 76;
        let menu_x = width.saturating_sub(menu_width + 8);
        let menu_y = bar_y.saturating_sub(menu_height + 8);
        fill_rounded_rect(
            canvas,
            menu_x + 3,
            menu_y + 4,
            menu_width,
            menu_height,
            10,
            SHADOW,
            150,
        );
        fill_rounded_rect(
            canvas,
            menu_x,
            menu_y,
            menu_width,
            menu_height,
            10,
            Color::rgb(31, 38, 49),
            u8::MAX,
        );
        let options = [
            ("SHUT DOWN", DocumentAction::Shutdown),
            ("RESTART", DocumentAction::Reboot),
        ];
        for (index, (label, action)) in options.iter().enumerate() {
            let item_y = menu_y + 10 + index * 30;
            let is_hovered = focused_action == Some(*action);
            draw_text(
                canvas,
                menu_x + 12,
                item_y + 8,
                label,
                if is_hovered { ACCENT } else { TEXT },
                1,
                menu_x + menu_width - 8,
            );
            add_link(
                &mut layout,
                *action,
                menu_x + 6,
                item_y,
                menu_width.saturating_sub(12),
                28,
            );
        }
    }
    layout
}

pub fn taskbar_status_damage(width: usize, height: usize) -> Rect {
    if width == 0 || height < 28 {
        return Rect::default();
    }

    let status_width = if width >= 800 {
        320
    } else if width >= 520 {
        190
    } else {
        80
    };
    let status_x = width.saturating_sub(status_width + 16);
    Rect::new(
        status_x,
        height.saturating_sub(TASKBAR_HEIGHT),
        width.saturating_sub(status_x),
        TASKBAR_HEIGHT,
    )
    .intersect(Rect::new(0, 0, width, height))
}

pub fn taskbar_menu_damage(width: usize, height: usize, power_menu: bool) -> Rect {
    if width == 0 || height < 28 {
        return Rect::default();
    }

    let bar_y = height.saturating_sub(TASKBAR_HEIGHT);
    let (menu, button) = if power_menu {
        let menu_width = 132.min(width.saturating_sub(16));
        let menu_height = 76;
        let menu_x = width.saturating_sub(menu_width + 8);
        let menu_y = bar_y.saturating_sub(menu_height + 8);
        (
            Rect::new(
                menu_x.saturating_sub(3),
                menu_y,
                menu_width.saturating_add(6),
                menu_height.saturating_add(4),
            ),
            Rect::new(width.saturating_sub(42), bar_y + 4, 34, 32),
        )
    } else {
        let menu_width = 208.min(width.saturating_sub(16));
        let menu_height = 280;
        let menu_x: usize = 8;
        let menu_y = bar_y.saturating_sub(menu_height + 8);
        (
            Rect::new(
                menu_x.saturating_sub(3),
                menu_y,
                menu_width.saturating_add(6),
                menu_height.saturating_add(4),
            ),
            Rect::new(8, bar_y + 4, 80, 32),
        )
    };
    menu.union(button).intersect(Rect::new(0, 0, width, height))
}

fn draw_uptime(canvas: &mut impl Canvas, x: usize, y: usize, ticks: u64, right: usize) {
    let total_seconds = ticks / 100;
    let hours = total_seconds / 3600;
    let minutes = (total_seconds / 60) % 60;
    draw_text(canvas, x, y, "UP", MUTED, 1, right);
    let mut cursor_x = x + 20;
    cursor_x += draw_small_number(canvas, cursor_x, y, hours, right);
    draw_text(canvas, cursor_x, y, ":", MUTED, 1, right);
    cursor_x += 8;
    if minutes < 10 {
        draw_text(canvas, cursor_x, y, "0", ACCENT, 1, right);
        cursor_x += 8;
    }
    cursor_x += draw_small_number(canvas, cursor_x, y, minutes, right);
    let _ = draw_text(canvas, cursor_x, y, "h", MUTED, 1, right);
}

fn draw_usage_percent(
    canvas: &mut impl Canvas,
    x: usize,
    y: usize,
    label: &str,
    value: Option<u8>,
    right: usize,
) -> usize {
    draw_text(canvas, x, y, label, MUTED, 1, right);
    let mut cursor_x = x + label.len() * 8 + 4;
    cursor_x += draw_optional_small_number(canvas, cursor_x, y, value.map(u64::from), right);
    draw_text(canvas, cursor_x, y, "%", MUTED, 1, right);
    cursor_x + 12
}

fn draw_optional_small_number(
    canvas: &mut impl Canvas,
    x: usize,
    y: usize,
    value: Option<u64>,
    right: usize,
) -> usize {
    match value {
        Some(value) => draw_small_number(canvas, x, y, value, right),
        None => {
            draw_text(canvas, x, y, "--", MUTED, 1, right);
            16
        }
    }
}

fn draw_small_number(
    canvas: &mut impl Canvas,
    x: usize,
    y: usize,
    mut value: u64,
    right: usize,
) -> usize {
    let mut digits = [0; 20];
    let mut start = digits.len();

    if value == 0 {
        start -= 1;
        digits[start] = b'0';
    } else {
        while value > 0 {
            start -= 1;
            digits[start] = b'0' + (value % 10) as u8;
            value /= 10;
        }
    }

    let text = core::str::from_utf8(&digits[start..]).expect("decimal digits are ASCII");
    let _ = draw_text(canvas, x, y, text, ACCENT, 1, right);
    text.len() * 8
}
