use super::*;

pub fn render_document(canvas: &mut impl Canvas, document: &Document<'_>) -> DocumentLayout {
    render_document_with_focus(canvas, document, None)
}

pub fn render_document_with_focus(
    canvas: &mut impl Canvas,
    document: &Document<'_>,
    focused_link: Option<usize>,
) -> DocumentLayout {
    render_document_inner(canvas, document, focused_link, true)
}

pub(super) fn render_window_document(
    canvas: &mut impl Canvas,
    document: &Document<'_>,
    focused_link: Option<usize>,
) -> DocumentLayout {
    render_document_inner(canvas, document, focused_link, false)
}

fn render_document_inner(
    canvas: &mut impl Canvas,
    document: &Document<'_>,
    focused_link: Option<usize>,
    show_document_header: bool,
) -> DocumentLayout {
    let mut layout = DocumentLayout::default();
    let width = canvas.width();
    let height = canvas.height();
    if width == 0 || height == 0 {
        return layout;
    }

    canvas.fill_rect(0, 0, width, height, BACKGROUND);
    let right = width.saturating_sub(24);
    let mut y = if show_document_header {
        canvas.fill_rect(0, 0, width, 68, PANEL);
        canvas.fill_rect(0, 0, 6, height, ACCENT);
        draw_text(canvas, 24, 20, document.title, TEXT, 2, right);
        canvas.fill_rect(24, 68, width.saturating_sub(48), 1, MUTED);
        92
    } else {
        22
    };

    let mut link_index = 0;
    for node in document.nodes {
        if y >= height.saturating_sub(48) {
            break;
        }

        y = match *node {
            Node::Heading(text) => {
                let next = draw_text(canvas, 24, y, text, ACCENT, 2, right);
                next.saturating_add(4)
            }
            Node::Paragraph(text) => {
                let next = draw_text(canvas, 24, y, text, TEXT, 1, right);
                next.saturating_add(8)
            }
            Node::Code(text) => {
                canvas.fill_rect(20, y.saturating_sub(4), width.saturating_sub(40), 30, PANEL);
                let next = draw_text(canvas, 30, y, text, CODE, 1, right);
                next.saturating_add(8)
            }
            Node::Link { label, action } => {
                if link_index < MAX_DOCUMENT_LINKS {
                    layout.links[link_index] = Some(LinkHitbox {
                        index: link_index,
                        action,
                        x: 20,
                        y: y.saturating_sub(3),
                        width: width.saturating_sub(40),
                        height: 20,
                    });
                    layout.link_count += 1;
                }
                if focused_link == Some(link_index) {
                    canvas.fill_rect(20, y.saturating_sub(3), width.saturating_sub(40), 20, PANEL);
                    canvas.fill_rect(20, y.saturating_sub(3), 3, 20, ACCENT);
                }
                canvas.fill_rect(24, y.saturating_add(4), 4, 12, LINK);
                let next = draw_text(canvas, 38, y, label, LINK, 1, right);
                canvas.fill_rect(
                    38,
                    next.saturating_sub(3),
                    width.saturating_sub(62),
                    1,
                    LINK,
                );
                link_index += 1;
                next.saturating_add(6)
            }
            Node::Metric {
                label,
                value,
                format,
                unit,
            } => {
                let value_y = draw_text(canvas, 24, y, label, MUTED, 1, right);
                let value_y = draw_number(canvas, 24, value_y, value, format, right);
                let next = if unit.is_empty() {
                    value_y
                } else {
                    draw_text(canvas, 24, value_y, unit, TEXT, 1, right)
                };
                next.saturating_add(8)
            }
            Node::Rule => {
                canvas.fill_rect(24, y.saturating_add(4), width.saturating_sub(48), 1, MUTED);
                y.saturating_add(16)
            }
        };
    }
    layout
}
