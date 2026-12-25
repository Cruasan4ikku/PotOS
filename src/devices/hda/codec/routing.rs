use super::super::*;
use super::commands::issue_codec_command;
use super::get_codec_parameter;

const MAX_OUTPUT_ROUTE_NODES: usize = 16;
const MAX_CONNECTIONS: usize = 127;

#[derive(Clone, Copy)]
pub(super) struct NodeRange {
    pub(super) start: u8,
    pub(super) end: usize,
}

#[derive(Clone, Copy)]
pub(super) struct OutputRoute {
    pub(super) nodes: [u8; MAX_OUTPUT_ROUTE_NODES],
    connection_indices: [u8; MAX_OUTPUT_ROUTE_NODES],
    pub(super) length: usize,
}

impl OutputRoute {
    const EMPTY: Self = Self {
        nodes: [0; MAX_OUTPUT_ROUTE_NODES],
        connection_indices: [0; MAX_OUTPUT_ROUTE_NODES],
        length: 0,
    };
}

struct ConnectionList {
    nodes: [u8; MAX_CONNECTIONS],
    length: usize,
}

pub(super) fn find_output_route(
    registers: &MmioRegion,
    frames: &[DmaFrame; 2],
    corb_entries: usize,
    rirb_entries: usize,
    codec_address: u8,
    widget_nodes: NodeRange,
    widget_capabilities: &[u32; HDA_NODE_ID_COUNT],
) -> Result<OutputRoute, Error> {
    let mut best_route = None;
    let mut best_score = u8::MAX;
    for node in widget_nodes.start as usize..widget_nodes.end {
        if widget_type(widget_capabilities[node]) != HDA_WIDGET_PIN {
            continue;
        }
        let pin_capabilities = get_codec_parameter(
            registers,
            frames,
            corb_entries,
            rirb_entries,
            codec_address,
            node as u8,
            HDA_PARAMETER_PIN_CAPABILITIES,
        )?;
        if pin_capabilities & HDA_PIN_CAP_OUTPUT == 0 {
            continue;
        }

        let default_configuration = issue_codec_command(
            registers,
            frames,
            corb_entries,
            rirb_entries,
            codec_address,
            node as u8,
            HDA_CODEC_GET_DEFAULT_CONFIGURATION,
            0,
        )?;
        let mut route = OutputRoute::EMPTY;
        route.nodes[0] = node as u8;
        let mut visited = [0u64; 2];
        set_node_visited(&mut visited, node as u8, true);
        if !find_output_path(
            registers,
            frames,
            corb_entries,
            rirb_entries,
            codec_address,
            widget_nodes,
            widget_capabilities,
            node as u8,
            0,
            &mut visited,
            &mut route,
        )? {
            continue;
        }

        let device_type = ((default_configuration >> 20) & 0x0F) as u8;
        let score = match device_type {
            0 => 0,
            1 => 1,
            2 => 2,
            _ => 3,
        };
        if score < best_score {
            best_score = score;
            best_route = Some(route);
        }
        if best_score == 0 {
            break;
        }
    }
    best_route.ok_or(Error::NoOutputRoute)
}

fn find_output_path(
    registers: &MmioRegion,
    frames: &[DmaFrame; 2],
    corb_entries: usize,
    rirb_entries: usize,
    codec_address: u8,
    widget_nodes: NodeRange,
    widget_capabilities: &[u32; HDA_NODE_ID_COUNT],
    current_node: u8,
    depth: usize,
    visited: &mut [u64; 2],
    route: &mut OutputRoute,
) -> Result<bool, Error> {
    if widget_type(widget_capabilities[usize::from(current_node)]) == HDA_WIDGET_AUDIO_OUTPUT {
        route.length = depth + 1;
        return Ok(true);
    }
    if depth + 1 >= MAX_OUTPUT_ROUTE_NODES
        || widget_capabilities[usize::from(current_node)] & HDA_WIDGET_CAP_CONNECTION_LIST == 0
    {
        return Ok(false);
    }

    let connections = read_connection_list(
        registers,
        frames,
        corb_entries,
        rirb_entries,
        codec_address,
        current_node,
    )?;
    for (connection_index, connected_node) in connections.nodes[..connections.length]
        .iter()
        .copied()
        .enumerate()
    {
        let connected_index = usize::from(connected_node);
        if connected_index < widget_nodes.start as usize
            || connected_index >= widget_nodes.end
            || node_is_visited(visited, connected_node)
        {
            continue;
        }

        route.nodes[depth + 1] = connected_node;
        route.connection_indices[depth] = connection_index as u8;
        set_node_visited(visited, connected_node, true);
        let found = find_output_path(
            registers,
            frames,
            corb_entries,
            rirb_entries,
            codec_address,
            widget_nodes,
            widget_capabilities,
            connected_node,
            depth + 1,
            visited,
            route,
        )?;
        set_node_visited(visited, connected_node, false);
        if found {
            return Ok(true);
        }
    }
    Ok(false)
}

fn read_connection_list(
    registers: &MmioRegion,
    frames: &[DmaFrame; 2],
    corb_entries: usize,
    rirb_entries: usize,
    codec_address: u8,
    node_id: u8,
) -> Result<ConnectionList, Error> {
    let descriptor = get_codec_parameter(
        registers,
        frames,
        corb_entries,
        rirb_entries,
        codec_address,
        node_id,
        HDA_PARAMETER_CONNECTION_LIST_LENGTH,
    )?;
    let is_long_form = descriptor & 0x80 != 0;
    let raw_count = (descriptor & 0x7F) as usize;
    let values_per_response = if is_long_form { 2 } else { 4 };
    let value_mask = if is_long_form { 0x7FFF } else { 0x7F };
    let range_mask = if is_long_form { 0x8000 } else { 0x80 };
    let mut list = ConnectionList {
        nodes: [0; MAX_CONNECTIONS],
        length: 0,
    };

    for first_index in (0..raw_count).step_by(values_per_response) {
        let response = issue_codec_command(
            registers,
            frames,
            corb_entries,
            rirb_entries,
            codec_address,
            node_id,
            HDA_CODEC_GET_CONNECTION_LIST,
            first_index as u32,
        )?;
        let entries = (raw_count - first_index).min(values_per_response);
        for offset in 0..entries {
            let shift = offset * if is_long_form { 16 } else { 8 };
            let entry = ((response >> shift) as usize) & (if is_long_form { 0xFFFF } else { 0xFF });
            let target = entry & value_mask;
            if target >= HDA_NODE_ID_COUNT {
                return Err(Error::InvalidConnectionList);
            }

            if entry & range_mask != 0 {
                let previous = list
                    .nodes
                    .get(list.length.wrapping_sub(1))
                    .copied()
                    .filter(|_| list.length != 0)
                    .ok_or(Error::InvalidConnectionList)?;
                if target <= usize::from(previous) {
                    return Err(Error::InvalidConnectionList);
                }
                for node in (usize::from(previous) + 1)..=target {
                    append_connection(&mut list, node as u8)?;
                }
            } else {
                append_connection(&mut list, target as u8)?;
            }
        }
    }
    Ok(list)
}

fn append_connection(list: &mut ConnectionList, node: u8) -> Result<(), Error> {
    let slot = list
        .nodes
        .get_mut(list.length)
        .ok_or(Error::InvalidConnectionList)?;
    *slot = node;
    list.length += 1;
    Ok(())
}

pub(super) fn configure_output_route(
    registers: &MmioRegion,
    frames: &[DmaFrame; 2],
    corb_entries: usize,
    rirb_entries: usize,
    codec_address: u8,
    audio_function_group: u8,
    widget_capabilities: &[u32; HDA_NODE_ID_COUNT],
    route: &OutputRoute,
) -> Result<(), Error> {
    issue_codec_command(
        registers,
        frames,
        corb_entries,
        rirb_entries,
        codec_address,
        audio_function_group,
        HDA_CODEC_SET_POWER_STATE,
        0,
    )?;
    for index in 0..route.length {
        let node = route.nodes[index];
        let capabilities = widget_capabilities[usize::from(node)];
        if capabilities & HDA_WIDGET_CAP_POWER != 0 {
            issue_codec_command(
                registers,
                frames,
                corb_entries,
                rirb_entries,
                codec_address,
                node,
                HDA_CODEC_SET_POWER_STATE,
                0,
            )?;
        }
        if widget_type(capabilities) == HDA_WIDGET_AUDIO_SELECTOR {
            issue_codec_command(
                registers,
                frames,
                corb_entries,
                rirb_entries,
                codec_address,
                node,
                HDA_CODEC_SET_CONNECTION_SELECT,
                u32::from(route.connection_indices[index]),
            )?;
        }
    }

    let output_pin = route.nodes[0];
    let current_control = issue_codec_command(
        registers,
        frames,
        corb_entries,
        rirb_entries,
        codec_address,
        output_pin,
        HDA_CODEC_GET_PIN_WIDGET_CONTROL,
        0,
    )?;
    issue_codec_command(
        registers,
        frames,
        corb_entries,
        rirb_entries,
        codec_address,
        output_pin,
        HDA_CODEC_SET_PIN_WIDGET_CONTROL,
        current_control | HDA_CODEC_OUTPUT_ENABLE,
    )?;
    Ok(())
}

fn widget_type(capabilities: u32) -> u8 {
    ((capabilities & HDA_WIDGET_TYPE_MASK) >> HDA_WIDGET_TYPE_SHIFT) as u8
}

fn node_is_visited(visited: &[u64; 2], node: u8) -> bool {
    let word = usize::from(node) / 64;
    let bit = 1u64 << (node % 64);
    visited[word] & bit != 0
}

fn set_node_visited(visited: &mut [u64; 2], node: u8, state: bool) {
    let word = usize::from(node) / 64;
    let bit = 1u64 << (node % 64);
    if state {
        visited[word] |= bit;
    } else {
        visited[word] &= !bit;
    }
}
