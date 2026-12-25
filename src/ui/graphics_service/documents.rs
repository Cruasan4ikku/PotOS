use alloc::vec;

use os_abi::{
    DOCUMENT_ACTION_HELP, DOCUMENT_ACTION_HOME, DOCUMENT_ACTION_MEMORY, DOCUMENT_CODE,
    DOCUMENT_HEADING, DOCUMENT_LINK, DOCUMENT_PARAGRAPH, DOCUMENT_RULE, GraphicsDocument,
    GraphicsDocumentNode, error as abi_error,
};

use super::render::{draw_surface_text, fill_surface_rect};
use super::{MAX_DOCUMENT_NODES, MAX_DOCUMENT_TEXT, SERVICE, Surface, errno};

pub(crate) fn syscall_document_render(handle: u64, user_document: u64) -> u64 {
    let Some(process_id) = crate::scheduler::current_user_process_id() else {
        return errno(abi_error::FAULT);
    };
    let mut document = GraphicsDocument::default();
    let document_bytes = unsafe {
        core::slice::from_raw_parts_mut(
            (&mut document as *mut GraphicsDocument).cast::<u8>(),
            core::mem::size_of::<GraphicsDocument>(),
        )
    };
    if crate::scheduler::copy_from_current_user(user_document, document_bytes).is_err() {
        return errno(abi_error::FAULT);
    }
    if document.title_len > MAX_DOCUMENT_TEXT as u32
        || document.node_count as usize > MAX_DOCUMENT_NODES
        || document.node_count == 0 && document.title_len == 0
    {
        return errno(abi_error::INVALID_ARGUMENT);
    }

    let mut title = [0u8; MAX_DOCUMENT_TEXT];
    if document.title_len != 0
        && crate::scheduler::copy_from_current_user(
            document.title_ptr,
            &mut title[..document.title_len as usize],
        )
        .is_err()
    {
        return errno(abi_error::FAULT);
    }

    let mut nodes = [GraphicsDocumentNode::default(); MAX_DOCUMENT_NODES];
    if document.node_count != 0 {
        let byte_count =
            core::mem::size_of::<GraphicsDocumentNode>() * document.node_count as usize;
        let mut bytes = vec![0u8; byte_count];
        if crate::scheduler::copy_from_current_user(document.nodes_ptr, &mut bytes).is_err() {
            return errno(abi_error::FAULT);
        }
        for (index, node) in nodes
            .iter_mut()
            .enumerate()
            .take(document.node_count as usize)
        {
            let offset = index * core::mem::size_of::<GraphicsDocumentNode>();
            unsafe {
                core::ptr::copy_nonoverlapping(
                    bytes.as_ptr().add(offset),
                    node as *mut GraphicsDocumentNode as *mut u8,
                    core::mem::size_of::<GraphicsDocumentNode>(),
                );
            }
        }
    }

    let state = SERVICE.lock();
    let Some(surface) = state
        .surfaces
        .iter_mut()
        .flatten()
        .find(|surface| surface.handle == handle && surface.process_id == process_id)
    else {
        SERVICE.unlock();
        return errno(abi_error::BAD_DESCRIPTOR);
    };
    surface.links = [0; MAX_DOCUMENT_NODES];
    surface.link_count = 0;
    surface.link_boxes = [(0, 0, 0, 0, 0); MAX_DOCUMENT_NODES];

    fill_surface_rect(surface, 0, 0, surface.width, surface.height, 0x00_0E_12_1E);
    fill_surface_rect(surface, 0, 0, surface.width, 68, 0x00_18_1F_30);
    fill_surface_rect(surface, 0, 0, 6, surface.height, 0x00_54_D2_BE);
    if document.title_len != 0 {
        draw_surface_text(
            surface,
            24,
            20,
            0x00_E1_E9_F5,
            2,
            &title[..document.title_len as usize],
        );
    }

    let mut y = 92u32;
    for node in nodes.iter().take(document.node_count as usize) {
        if y >= surface.height.saturating_sub(8) {
            break;
        }
        if node.text_len > MAX_DOCUMENT_TEXT as u32 {
            SERVICE.unlock();
            return errno(abi_error::INVALID_ARGUMENT);
        }
        let mut text = [0u8; MAX_DOCUMENT_TEXT];
        if node.text_len != 0
            && crate::scheduler::copy_from_current_user(
                node.text_ptr,
                &mut text[..node.text_len as usize],
            )
            .is_err()
        {
            SERVICE.unlock();
            return errno(abi_error::FAULT);
        }
        match node.kind {
            DOCUMENT_HEADING => {
                draw_surface_text(
                    surface,
                    24,
                    y,
                    0x00_54_D2_BE,
                    2,
                    &text[..node.text_len as usize],
                );
                y = y.saturating_add(20);
            }
            DOCUMENT_PARAGRAPH => {
                draw_surface_text(
                    surface,
                    24,
                    y,
                    0x00_E1_E9_F5,
                    1,
                    &text[..node.text_len as usize],
                );
                y = y.saturating_add(14);
            }
            DOCUMENT_CODE => {
                fill_surface_rect(
                    surface,
                    20,
                    y.saturating_sub(4),
                    surface.width.saturating_sub(40),
                    30,
                    0x00_18_1F_30,
                );
                draw_surface_text(
                    surface,
                    30,
                    y,
                    0x00_93_E2_A4,
                    1,
                    &text[..node.text_len as usize],
                );
                y = y.saturating_add(38);
            }
            DOCUMENT_LINK => {
                if surface.link_count < MAX_DOCUMENT_NODES {
                    let action = node.action.min(DOCUMENT_ACTION_HELP);
                    if matches!(
                        action,
                        DOCUMENT_ACTION_HOME | DOCUMENT_ACTION_MEMORY | DOCUMENT_ACTION_HELP
                    ) {
                        let index = surface.link_count;
                        surface.links[index] = action;
                        surface.link_boxes[index] = (
                            20,
                            y.saturating_sub(3),
                            surface.width.saturating_sub(40),
                            20,
                            action,
                        );
                        surface.link_count += 1;
                    }
                }
                fill_surface_rect(surface, 24, y.saturating_add(4), 4, 12, 0x00_6E_B2_FF);
                draw_surface_text(
                    surface,
                    38,
                    y,
                    0x00_6E_B2_FF,
                    1,
                    &text[..node.text_len as usize],
                );
                y = y.saturating_add(20);
            }
            DOCUMENT_RULE => {
                fill_surface_rect(
                    surface,
                    24,
                    y.saturating_add(4),
                    surface.width.saturating_sub(48),
                    1,
                    0x00_8F_9E_B5,
                );
                y = y.saturating_add(16);
            }
            _ => {}
        }
    }
    SERVICE.unlock();
    0
}

pub(crate) fn syscall_document_hit_test(handle: u64, x: u32, y: u32) -> u64 {
    let Some(process_id) = crate::scheduler::current_user_process_id() else {
        return errno(abi_error::FAULT);
    };
    let state = SERVICE.lock();
    let Some(surface) = state
        .surfaces
        .iter()
        .flatten()
        .find(|surface| surface.handle == handle && surface.process_id == process_id)
    else {
        SERVICE.unlock();
        return errno(abi_error::BAD_DESCRIPTOR);
    };
    let action = document_hit_test(surface, x, y);
    SERVICE.unlock();
    u64::from(action)
}

pub(super) fn document_hit_test(surface: &Surface, x: u32, y: u32) -> u32 {
    for &(box_x, box_y, width, height, action) in surface.link_boxes.iter().take(surface.link_count)
    {
        if x >= box_x
            && y >= box_y
            && x < box_x.saturating_add(width)
            && y < box_y.saturating_add(height)
        {
            return action;
        }
    }
    0
}
