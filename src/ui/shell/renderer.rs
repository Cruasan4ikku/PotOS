use super::*;
use core::arch::asm;

#[path = "renderer/pages.rs"]
mod pages;

use pages::{render_allocation, render_error};
pub(super) use pages::{render_page, render_page_region, render_page_regions};

pub(super) fn allocate_frame(
    hhdm_offset: u64,
    display: &mut Option<Console<'_>>,
    navigation: &mut Navigation,
    summary: MemorySummary,
) {
    match memory::with_global_allocator(|allocator| allocator.allocate_frame()) {
        Ok(Ok(Some(frame))) => match verify_and_zero_frame(frame, hhdm_offset) {
            Ok(()) => {
                serial::write_str("Allocated and tested physical frame ");
                serial::write_hex(frame);
                serial::write_str("\r\n");
                render_allocation(display, navigation, frame, summary, hhdm_offset);
            }
            Err(()) => {
                serial::write_str("error: frame could not be accessed through HHDM\r\n");
                render_error(
                    display,
                    navigation,
                    "Frame access failed",
                    "The allocated frame failed its HHDM test.",
                    summary,
                    hhdm_offset,
                );
            }
        },
        Ok(Ok(None)) => {
            serial::write_str("error: no free physical frames\r\n");
            render_error(
                display,
                navigation,
                "Allocation failed",
                "No free physical frames are available.",
                summary,
                hhdm_offset,
            );
        }
        Ok(Err(_)) | Err(_) => {
            serial::write_str("error: invalid memory-map region\r\n");
            render_error(
                display,
                navigation,
                "Allocation failed",
                "The memory map contains an invalid region.",
                summary,
                hhdm_offset,
            );
        }
    }
}

pub(super) fn show_action(
    display: &mut Option<Console<'_>>,
    navigation: &mut Navigation,
    action: DocumentAction,
    summary: MemorySummary,
    hhdm_offset: u64,
) {
    navigation.pointer_focus_pending = false;
    let menu_damage = match action {
        DocumentAction::StartMenu => display
            .as_ref()
            .map(|canvas| graphics::taskbar_menu_damage(canvas.width(), canvas.height(), false)),
        DocumentAction::PowerMenu => display
            .as_ref()
            .map(|canvas| graphics::taskbar_menu_damage(canvas.width(), canvas.height(), true)),
        _ => None,
    };
    match action {
        DocumentAction::WindowClose => {
            if let Some(task) = navigation.active_task {
                navigation.close_task(task);
            }
            select_active_page(navigation);
        }
        DocumentAction::WindowMinimize => {
            if let Some(task) = navigation.active_task {
                navigation.minimize_task(task);
            }
            select_active_page(navigation);
        }
        DocumentAction::WindowMaximize => {
            if let Some(task) = navigation.active_task
                && let Some(bit) = Navigation::task_bit(task)
            {
                navigation.window_maximized_mask ^= bit;
            }
        }
        DocumentAction::StartMenu => {
            navigation.start_menu_open = !navigation.start_menu_open;
            navigation.power_menu_open = false;
        }
        DocumentAction::PowerMenu => {
            navigation.power_menu_open = !navigation.power_menu_open;
            navigation.start_menu_open = false;
        }
        DocumentAction::Shutdown => crate::power::shutdown(),
        DocumentAction::Reboot => crate::power::reboot(),
        DocumentAction::Doom => {
            navigation.start_menu_open = false;
            navigation.power_menu_open = false;
            run_user_program("bin/hello-doom.elf", &[]);
            navigation.page = Page::Home;
            navigation.active_task = None;
        }
        DocumentAction::Home => {
            navigation.page = Page::Home;
            navigation.active_task = None;
            navigation.start_menu_open = false;
            navigation.power_menu_open = false;
        }
        DocumentAction::Memory => {
            open_task(navigation, action);
            navigation.page = Page::Memory;
        }
        DocumentAction::Help | DocumentAction::Terminal => {
            open_task(navigation, DocumentAction::Terminal);
            navigation.page = Page::Help;
        }
        DocumentAction::Files => {
            let already_open =
                Navigation::task_bit(action).is_some_and(|bit| navigation.task_mask & bit != 0);
            open_task(navigation, action);
            if already_open {
                navigation.page = Page::Files;
            } else {
                file_manager::open(navigation);
            }
        }
        DocumentAction::FileManagerItem(_)
        | DocumentAction::FileManagerParent
        | DocumentAction::FileManagerRefresh
        | DocumentAction::FileManagerNewFile
        | DocumentAction::FileManagerRename
        | DocumentAction::FileManagerDelete
        | DocumentAction::FileManagerPrevious
        | DocumentAction::FileManagerNext
        | DocumentAction::FileManagerBack
        | DocumentAction::FileManagerThisPc
        | DocumentAction::FileManagerRoot => file_manager::handle_action(navigation, action),
        DocumentAction::EditorNew | DocumentAction::EditorOpen | DocumentAction::EditorSave => {
            super::editor::handle_action(navigation, action);
        }
        DocumentAction::EditorTextArea => {}
        DocumentAction::Editor => {
            super::editor::open_app(navigation, None);
        }
        DocumentAction::Settings => {
            open_task(navigation, action);
            navigation.page = Page::Settings;
        }
        DocumentAction::SettingsVolumeDown => crate::audio_service::adjust_master_volume(-10),
        DocumentAction::SettingsVolumeUp => crate::audio_service::adjust_master_volume(10),
    }
    navigation.focused_link = None;
    if let Some(bounds) = menu_damage {
        render_page_region(display, navigation, summary, hhdm_offset, Some(bounds));
    } else {
        render_page(display, navigation, summary, hhdm_offset);
    }
}

fn task_bit(action: DocumentAction) -> u8 {
    Navigation::task_bit(action).unwrap_or(0)
}

fn open_task(navigation: &mut Navigation, action: DocumentAction) {
    let already_open = navigation.task_mask & task_bit(action) != 0;
    let was_active = navigation.active_task == Some(action);
    navigation.raise_task(action);
    if action == DocumentAction::Settings && !already_open {
        navigation.window_maximized_mask |= task_bit(action);
    }
    if already_open && !was_active {
        navigation.page = page_for_task(action);
    }
    navigation.start_menu_open = false;
    navigation.power_menu_open = false;
}

fn page_for_task(action: DocumentAction) -> Page {
    match action {
        DocumentAction::Terminal | DocumentAction::Help => Page::Help,
        DocumentAction::Files => Page::Files,
        DocumentAction::Editor => Page::Editor,
        DocumentAction::Settings => Page::Settings,
        DocumentAction::Memory => Page::Memory,
        _ => Page::Home,
    }
}

fn select_active_page(navigation: &mut Navigation) {
    navigation.page = navigation
        .active_task
        .map(page_for_task)
        .unwrap_or(Page::Home);
}

pub(super) fn handle_key(
    key: keyboard::Key,
    display: &mut Option<Console<'_>>,
    navigation: &mut Navigation,
    summary: MemorySummary,
    hhdm_offset: u64,
) {
    if display.is_none() {
        return;
    }

    match key {
        keyboard::Key::Tab | keyboard::Key::ArrowDown => {
            navigation.pointer_focus_pending = false;
            focus_link(display, navigation, true, summary, hhdm_offset);
        }
        keyboard::Key::ArrowUp => {
            navigation.pointer_focus_pending = false;
            focus_link(display, navigation, false, summary, hhdm_offset);
        }
        keyboard::Key::Enter => {
            if let Some(index) = navigation.focused_link {
                if let Some(action) = navigation.link_action(index) {
                    report_open_action(action);
                    if let DocumentAction::FileManagerItem(item) = action {
                        file_manager::open_item(navigation, usize::from(item));
                        render_page(display, navigation, summary, hhdm_offset);
                    } else {
                        show_action(display, navigation, action, summary, hhdm_offset);
                    }
                }
            }
        }
        keyboard::Key::Escape => {
            if navigation.start_menu_open || navigation.power_menu_open {
                let menu_damage = display.as_ref().map(|canvas| {
                    graphics::taskbar_menu_damage(
                        canvas.width(),
                        canvas.height(),
                        navigation.power_menu_open,
                    )
                });
                navigation.start_menu_open = false;
                navigation.power_menu_open = false;
                navigation.focused_link = None;
                if let Some(bounds) = menu_damage {
                    render_page_region(display, navigation, summary, hhdm_offset, Some(bounds));
                } else {
                    render_page(display, navigation, summary, hhdm_offset);
                }
            }
        }
        keyboard::Key::Backspace
        | keyboard::Key::ArrowLeft
        | keyboard::Key::ArrowRight
        | keyboard::Key::Control
        | keyboard::Key::Shift
        | keyboard::Key::Alt
        | keyboard::Key::Character(_) => {}
    }
}

fn focus_link(
    display: &mut Option<Console<'_>>,
    navigation: &mut Navigation,
    forward: bool,
    summary: MemorySummary,
    hhdm_offset: u64,
) {
    if let Some((index, count)) = navigation.move_focus(forward) {
        render_page(display, navigation, summary, hhdm_offset);
        serial::write_str("GUI: focused link ");
        serial::write_decimal(index as u64 + 1);
        serial::write_byte(b'/');
        serial::write_decimal(count as u64);
        serial::write_str("\r\n");
    }
}

pub(super) fn handle_pending_mouse(
    mouse: &mut mouse::Mouse,
    display: &mut Option<Console<'_>>,
    navigation: &mut Navigation,
    summary: MemorySummary,
    hhdm_offset: u64,
    input: &[u8],
) {
    let Some(canvas) = display.as_ref() else {
        return;
    };
    let (width, height) = (canvas.width(), canvas.height());
    if width == 0 || height == 0 {
        return;
    }

    let (mut x, mut y) = navigation.pointer_target;
    let mut pressed_at = None;
    let mut double_clicked_file = None;
    let mut clicked = false;
    let mut window_moved = false;
    let mut received_event = false;
    while let Some(event) = mouse.poll_event() {
        let left_was_down = navigation.mouse_buttons & 0x01 != 0;
        let left_pressed = event.pressed_buttons & 0x01 != 0;
        navigation.mouse_buttons = event.buttons;
        if left_was_down && event.buttons & 0x01 == 0 {
            navigation.dragging_window = None;
        }
        if crate::input_service::route_pointer(event) {
            continue;
        }
        received_event = true;
        x = move_pointer_axis(x, event.delta_x, width);
        y = move_pointer_axis(y, event.delta_y, height);
        if left_pressed {
            clicked = true;
            pressed_at = Some((x, y));
        }
        if event.buttons & 0x01 != 0 && navigation.dragging_window.is_some() {
            window_moved |= navigation.drag_window(x, y, width, height);
        }
    }
    if !received_event {
        return;
    }

    navigation.pointer_target = (x, y);
    update_mouse_focus(navigation, x, y);
    if clicked {
        serial::write_str("GUI: mouse click at ");
        serial::write_decimal(x as u64);
        serial::write_byte(b',');
        serial::write_decimal(y as u64);
        serial::write_str("\r\n");
    }

    let mut clicked_action = None;
    if clicked && input.is_empty() {
        let press = pressed_at.unwrap_or((x, y));
        if focus_window_at(navigation, press.0, press.1, width, height) {
            render_page(display, navigation, summary, hhdm_offset);
        }
        let titlebar_window =
            window_at(navigation, press.0, press.1, width, height).filter(|(_, bounds)| {
                press.1 >= bounds.y
                    && press.1 < bounds.y.saturating_add(38)
                    && press.0 < bounds.x.saturating_add(bounds.width.saturating_sub(96))
            });
        if let Some((task, bounds)) = titlebar_window {
            if navigation.mouse_buttons & 0x01 != 0 {
                navigation.begin_window_drag(task, bounds, press.0, press.1);
                window_moved |= navigation.drag_window(x, y, width, height);
            }
        } else {
            clicked_action = navigation.links.link_at(x, y).map(|hitbox| hitbox.action);
        }
    }
    if window_moved {
        render_page(display, navigation, summary, hhdm_offset);
        render_input_line(
            display,
            input,
            &mut navigation.cursor,
            navigation.console_open,
        );
        update_mouse_focus(navigation, x, y);
    }

    if let Some(DocumentAction::FileManagerItem(index)) = clicked_action {
        let tick = arch::x86_64::timer_ticks();
        if navigation.last_file_click == Some(index)
            && tick.saturating_sub(navigation.last_file_click_tick) <= DOUBLE_CLICK_TICKS
        {
            double_clicked_file = Some(index);
            navigation.last_file_click = None;
        } else {
            navigation.last_file_click = Some(index);
            navigation.last_file_click_tick = tick;
        }
    } else if clicked {
        navigation.last_file_click = None;
    }

    if let Some(index) = double_clicked_file {
        file_manager::open_item(navigation, usize::from(index));
        render_page(display, navigation, summary, hhdm_offset);
        render_input_line(
            display,
            input,
            &mut navigation.cursor,
            navigation.console_open,
        );
        update_mouse_focus(navigation, x, y);
    } else if let Some(action) = clicked_action {
        if action == DocumentAction::EditorTextArea {
            super::editor::set_cursor_from_pointer(navigation, x, y, width, height);
            render_page(display, navigation, summary, hhdm_offset);
        } else {
            report_open_action(action);
            show_action(display, navigation, action, summary, hhdm_offset);
        }
        render_input_line(
            display,
            input,
            &mut navigation.cursor,
            navigation.console_open,
        );
        update_mouse_focus(navigation, x, y);
    }
}

fn focus_window_at(
    navigation: &mut Navigation,
    x: usize,
    y: usize,
    width: usize,
    height: usize,
) -> bool {
    let Some((task, _)) = window_at(navigation, x, y, width, height) else {
        return false;
    };
    if navigation.active_task == Some(task) {
        return false;
    }
    navigation.raise_task(task);
    navigation.page = match task {
        DocumentAction::Terminal | DocumentAction::Help => Page::Help,
        DocumentAction::Files => Page::Files,
        DocumentAction::Editor => Page::Editor,
        DocumentAction::Settings => Page::Settings,
        DocumentAction::Memory => Page::Memory,
        _ => Page::Home,
    };
    navigation.focused_link = None;
    true
}

fn window_at(
    navigation: &Navigation,
    x: usize,
    y: usize,
    width: usize,
    height: usize,
) -> Option<(DocumentAction, graphics::Rect)> {
    navigation
        .window_order
        .iter()
        .rev()
        .flatten()
        .copied()
        .find_map(|task| {
            if navigation.is_minimized(task) {
                return None;
            }
            let bounds = navigation.window_bounds(task, width, height);
            let contains = x >= bounds.x
                && y >= bounds.y
                && x < bounds.x.saturating_add(bounds.width)
                && y < bounds.y.saturating_add(bounds.height);
            contains.then_some((task, bounds))
        })
}

fn update_mouse_focus(navigation: &mut Navigation, x: usize, y: usize) {
    navigation.pointer_focus_target = navigation.links.pointer_target_at(x, y);
    navigation.pointer_focus_pending = true;
}

fn move_pointer_axis(current: usize, delta: i16, limit: usize) -> usize {
    let moved = if delta < 0 {
        current.saturating_sub(usize::from(delta.unsigned_abs()))
    } else {
        current.saturating_add(delta as usize)
    };
    moved.min(limit.saturating_sub(1))
}

fn report_open_action(action: DocumentAction) {
    match action {
        DocumentAction::Home => serial::write_str("GUI: opening home\r\n"),
        DocumentAction::Memory => serial::write_str("GUI: opening memory\r\n"),
        DocumentAction::Help => serial::write_str("GUI: opening command reference\r\n"),
        DocumentAction::Terminal => serial::write_str("GUI: opening terminal reference\r\n"),
        DocumentAction::Files => serial::write_str("GUI: opening files\r\n"),
        DocumentAction::Editor => serial::write_str("GUI: opening editor\r\n"),
        DocumentAction::Settings => serial::write_str("GUI: opening settings\r\n"),
        DocumentAction::Doom => serial::write_str("GUI: launching Doom\r\n"),
        DocumentAction::StartMenu => serial::write_str("GUI: toggling Start menu\r\n"),
        DocumentAction::PowerMenu => serial::write_str("GUI: toggling power menu\r\n"),
        DocumentAction::WindowClose => serial::write_str("GUI: closing window\r\n"),
        DocumentAction::WindowMinimize => serial::write_str("GUI: minimizing window\r\n"),
        DocumentAction::WindowMaximize => serial::write_str("GUI: toggling window size\r\n"),
        DocumentAction::Shutdown => serial::write_str("Power: shutting down\r\n"),
        DocumentAction::Reboot => serial::write_str("Power: rebooting\r\n"),
        DocumentAction::FileManagerItem(_) => serial::write_str("Files: item selected\r\n"),
        DocumentAction::FileManagerParent
        | DocumentAction::FileManagerRefresh
        | DocumentAction::FileManagerNewFile
        | DocumentAction::FileManagerRename
        | DocumentAction::FileManagerDelete
        | DocumentAction::FileManagerPrevious
        | DocumentAction::FileManagerNext
        | DocumentAction::FileManagerBack
        | DocumentAction::FileManagerThisPc
        | DocumentAction::FileManagerRoot
        | DocumentAction::EditorNew
        | DocumentAction::EditorOpen
        | DocumentAction::EditorSave
        | DocumentAction::EditorTextArea
        | DocumentAction::SettingsVolumeDown
        | DocumentAction::SettingsVolumeUp => {}
    }
}

const DOUBLE_CLICK_TICKS: u64 = 50;

pub(super) fn trigger_invalid_opcode() -> ! {
    serial::write_str("Triggering invalid-opcode exception\r\n");
    unsafe {
        asm!("ud2", options(noreturn));
    }
}
