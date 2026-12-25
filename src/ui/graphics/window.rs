use super::document::render_window_document;
use super::icons::{FileIcon, draw_file_icon};
use super::*;

const TITLEBAR_HEIGHT: usize = 38;
const WINDOW_MIN_WIDTH: usize = 340;
const WINDOW_MAX_WIDTH: usize = 560;
const WINDOW_HOVER: Color = Color::rgb(53, 68, 89);

pub fn render_window(
    canvas: &mut impl Canvas,
    document: &Document<'_>,
    focused_link: Option<usize>,
    maximized: bool,
) -> DocumentLayout {
    render_window_custom(canvas, document.title, focused_link, maximized, |view| {
        render_window_document(view, document, focused_link)
    })
}

pub fn render_window_custom<C, F>(
    canvas: &mut C,
    title: &str,
    focused_link: Option<usize>,
    maximized: bool,
    render_body: F,
) -> DocumentLayout
where
    C: Canvas,
    F: FnOnce(&mut CanvasView<'_, C>) -> DocumentLayout,
{
    let width = canvas.width();
    let height = canvas.height();
    let taskbar_y = height.saturating_sub(40);
    if width == 0 || taskbar_y < 60 {
        return DocumentLayout::default();
    }

    let window_width = if maximized {
        width.saturating_sub(12)
    } else {
        (width * 48 / 100).clamp(WINDOW_MIN_WIDTH.min(width), WINDOW_MAX_WIDTH.min(width))
    };
    let window_height = if maximized {
        taskbar_y.saturating_sub(12)
    } else {
        (taskbar_y * 58 / 100).clamp(240.min(taskbar_y), 400.min(taskbar_y))
    };
    let window_center_x = width.saturating_mul(2) / 3;
    let window_x = window_center_x
        .saturating_sub(window_width / 2)
        .min(width.saturating_sub(window_width));
    let window_y = if maximized {
        6
    } else {
        taskbar_y.saturating_sub(window_height + 16) / 2
    };
    render_window_custom_at(
        canvas,
        title,
        focused_link,
        Rect::new(window_x, window_y, window_width, window_height),
        render_body,
    )
}

pub fn window_bounds(width: usize, height: usize, maximized: bool, cascade: usize) -> Rect {
    let taskbar_y = height.saturating_sub(40);
    let window_width = if maximized {
        width.saturating_sub(12)
    } else {
        (width * 48 / 100).clamp(WINDOW_MIN_WIDTH.min(width), WINDOW_MAX_WIDTH.min(width))
    };
    let window_height = if maximized {
        taskbar_y.saturating_sub(12)
    } else {
        (taskbar_y * 58 / 100).clamp(240.min(taskbar_y), 400.min(taskbar_y))
    };
    let base_x = width
        .saturating_mul(2)
        .saturating_div(3)
        .saturating_sub(window_width / 2)
        .min(width.saturating_sub(window_width));
    let base_y = if maximized {
        6
    } else {
        taskbar_y.saturating_sub(window_height + 16) / 2
    };
    let offset = if maximized { 0 } else { cascade * 28 };
    let max_x = width.saturating_sub(window_width);
    let max_y = taskbar_y.saturating_sub(window_height);
    Rect::new(
        base_x.saturating_add(offset).min(max_x),
        base_y.saturating_add(offset / 2).min(max_y),
        window_width,
        window_height,
    )
}

pub fn window_bounds_at(width: usize, height: usize, maximized: bool, x: usize, y: usize) -> Rect {
    let size = window_bounds(width, height, maximized, 0);
    let taskbar_y = height.saturating_sub(40);
    let max_x = width.saturating_sub(size.width);
    let max_y = taskbar_y.saturating_sub(size.height);
    Rect::new(x.min(max_x), y.min(max_y), size.width, size.height)
}

pub fn render_window_custom_at<C, F>(
    canvas: &mut C,
    title: &str,
    focused_link: Option<usize>,
    bounds: Rect,
    render_body: F,
) -> DocumentLayout
where
    C: Canvas,
    F: FnOnce(&mut CanvasView<'_, C>) -> DocumentLayout,
{
    let mut layout = DocumentLayout::default();
    let window_x = bounds.x;
    let window_y = bounds.y;
    let window_width = bounds.width;
    let window_height = bounds.height;
    if window_width < 80 || window_height < TITLEBAR_HEIGHT + 48 {
        return layout;
    }

    fill_rounded_rect(
        canvas,
        window_x.saturating_add(5),
        window_y.saturating_add(7),
        window_width,
        window_height,
        10,
        SHADOW,
        150,
    );
    fill_rounded_rect(
        canvas,
        window_x,
        window_y,
        window_width,
        window_height,
        9,
        BORDER,
        u8::MAX,
    );
    fill_rounded_rect(
        canvas,
        window_x.saturating_add(1),
        window_y.saturating_add(1),
        window_width.saturating_sub(2),
        window_height.saturating_sub(2),
        8,
        BACKGROUND,
        u8::MAX,
    );

    {
        let body_y = window_y.saturating_add(TITLEBAR_HEIGHT);
        let mut view = CanvasView {
            parent: canvas,
            x: window_x.saturating_add(1),
            y: body_y,
            width: window_width.saturating_sub(2),
            height: window_y
                .saturating_add(window_height)
                .saturating_sub(body_y)
                .saturating_sub(1),
        };
        layout = render_body(&mut view);
    }
    layout.translate(
        window_x.saturating_add(1),
        window_y.saturating_add(TITLEBAR_HEIGHT),
    );

    fill_rounded_rect(
        canvas,
        window_x.saturating_add(1),
        window_y.saturating_add(1),
        window_width.saturating_sub(2),
        TITLEBAR_HEIGHT,
        8,
        Color::rgb(28, 34, 44),
        u8::MAX,
    );
    canvas.fill_rect(
        window_x.saturating_add(1),
        window_y.saturating_add(TITLEBAR_HEIGHT.saturating_sub(8)),
        window_width.saturating_sub(2),
        8,
        Color::rgb(28, 34, 44),
    );
    if title == "Files" {
        draw_file_icon(canvas, window_x + 9, window_y + 10, 16, FileIcon::Folder);
    } else {
        draw_window_app_mark(canvas, window_x + 10, window_y + 12);
    }
    draw_text(
        canvas,
        window_x.saturating_add(30),
        window_y.saturating_add(12),
        title,
        TEXT,
        1,
        window_x.saturating_add(window_width).saturating_sub(100),
    );
    canvas.fill_rect(
        window_x.saturating_add(1),
        window_y.saturating_add(TITLEBAR_HEIGHT),
        window_width.saturating_sub(2),
        1,
        BORDER,
    );

    let button_y = window_y.saturating_add(1);
    let button_width = 32;
    let controls_left = window_x
        .saturating_add(window_width)
        .saturating_sub(button_width * 3);
    for (index, action) in [
        DocumentAction::WindowMinimize,
        DocumentAction::WindowMaximize,
        DocumentAction::WindowClose,
    ]
    .into_iter()
    .enumerate()
    {
        let x = controls_left + index * button_width;
        let hovered = focused_link == Some(layout.link_count);
        if hovered {
            canvas.fill_rect(
                x,
                button_y,
                button_width,
                TITLEBAR_HEIGHT.saturating_sub(1),
                if action == DocumentAction::WindowClose {
                    Color::rgb(150, 54, 60)
                } else {
                    WINDOW_HOVER
                },
            );
        }
        draw_window_control(canvas, x, button_y, button_width, action);
        add_link(
            &mut layout,
            action,
            x,
            button_y,
            button_width,
            TITLEBAR_HEIGHT,
        );
    }

    layout
}

fn draw_window_app_mark(canvas: &mut impl Canvas, x: usize, y: usize) {
    fill_rounded_rect(canvas, x, y, 14, 12, 3, Color::rgb(89, 119, 151), u8::MAX);
    canvas.fill_rect(x + 3, y + 3, 3, 3, Color::rgb(224, 232, 241));
    canvas.fill_rect(x + 8, y + 3, 3, 3, Color::rgb(224, 232, 241));
    canvas.fill_rect(x + 3, y + 7, 3, 2, Color::rgb(224, 232, 241));
}

fn draw_window_control(
    canvas: &mut impl Canvas,
    x: usize,
    y: usize,
    width: usize,
    action: DocumentAction,
) {
    let center = x + width / 2;
    let center_y = y + TITLEBAR_HEIGHT / 2;
    let color = Color::rgb(191, 199, 210);
    match action {
        DocumentAction::WindowMinimize => {
            canvas.fill_rect(center - 5, center_y + 4, 10, 1, color);
        }
        DocumentAction::WindowMaximize => {
            canvas.fill_rect(center - 5, center_y - 5, 10, 1, color);
            canvas.fill_rect(center - 5, center_y + 4, 10, 1, color);
            canvas.fill_rect(center - 5, center_y - 5, 1, 10, color);
            canvas.fill_rect(center + 4, center_y - 5, 1, 10, color);
        }
        DocumentAction::WindowClose => {
            for offset in 0..9 {
                canvas.fill_rect(center - 4 + offset, center_y - 4 + offset, 1, 1, color);
                canvas.fill_rect(center + 4 - offset, center_y - 4 + offset, 1, 1, color);
            }
        }
        _ => {}
    }
}
