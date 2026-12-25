use super::dma::{allocate_dma_frames, release_dma_frames};
use super::playback::start_playback_ring;
use super::*;

#[path = "codec/commands.rs"]
mod commands;
#[path = "codec/routing.rs"]
mod routing;

pub(super) use commands::issue_codec_command;
use commands::{setup_codec_rings, stop_codec_rings};
use routing::{NodeRange, configure_output_route, find_output_route};

pub(super) fn first_codec(codec_mask: u16) -> Option<u8> {
    (codec_mask != 0).then(|| codec_mask.trailing_zeros() as u8)
}

pub(super) fn discover_and_configure_codec(
    registers: &MmioRegion,
    hhdm_offset: u64,
    codec_address: u8,
    supports_64_bit_dma: bool,
    input_streams: u8,
    output_streams: u8,
) -> Result<CodecInfo, Error> {
    let frames = allocate_dma_frames(hhdm_offset, supports_64_bit_dma)?;
    let command_result =
        setup_codec_rings(registers, &frames).and_then(|(corb_entries, rirb_entries)| {
            discover_and_configure_codec_with_rings(
                registers,
                &frames,
                corb_entries,
                rirb_entries,
                codec_address,
                hhdm_offset,
                supports_64_bit_dma,
                input_streams,
                output_streams,
            )
        });

    stop_codec_rings(registers)?;
    release_dma_frames(&frames)?;
    command_result
}

pub(super) fn discover_and_configure_codec_with_rings(
    registers: &MmioRegion,
    frames: &[DmaFrame; 2],
    corb_entries: usize,
    rirb_entries: usize,
    codec_address: u8,
    hhdm_offset: u64,
    supports_64_bit_dma: bool,
    input_streams: u8,
    output_streams: u8,
) -> Result<CodecInfo, Error> {
    let vendor_id = get_codec_parameter(
        registers,
        frames,
        corb_entries,
        rirb_entries,
        codec_address,
        0,
        HDA_PARAMETER_VENDOR_ID,
    )?;
    let root_nodes = decode_node_range(get_codec_parameter(
        registers,
        frames,
        corb_entries,
        rirb_entries,
        codec_address,
        0,
        HDA_PARAMETER_NODE_COUNT,
    )?)?;
    let audio_function_group = find_audio_function_group(
        registers,
        frames,
        corb_entries,
        rirb_entries,
        codec_address,
        root_nodes,
    )?;
    let widget_nodes = decode_node_range(get_codec_parameter(
        registers,
        frames,
        corb_entries,
        rirb_entries,
        codec_address,
        audio_function_group,
        HDA_PARAMETER_NODE_COUNT,
    )?)?;

    let mut widget_capabilities = [0; HDA_NODE_ID_COUNT];
    for node in widget_nodes.start as usize..widget_nodes.end {
        widget_capabilities[node] = get_codec_parameter(
            registers,
            frames,
            corb_entries,
            rirb_entries,
            codec_address,
            node as u8,
            HDA_PARAMETER_WIDGET_CAPABILITIES,
        )?;
    }

    let route = find_output_route(
        registers,
        frames,
        corb_entries,
        rirb_entries,
        codec_address,
        widget_nodes,
        &widget_capabilities,
    )?;
    configure_output_route(
        registers,
        frames,
        corb_entries,
        rirb_entries,
        codec_address,
        audio_function_group,
        &widget_capabilities,
        &route,
    )?;
    start_playback_ring(
        registers,
        frames,
        corb_entries,
        rirb_entries,
        codec_address,
        route.nodes[route.length - 1],
        hhdm_offset,
        supports_64_bit_dma,
        input_streams,
        output_streams,
    )?;

    Ok(CodecInfo {
        vendor_id,
        audio_function_group,
        output_pin: route.nodes[0],
        output_converter: route.nodes[route.length - 1],
        route_nodes: route.length as u8,
        playback_ring_started: true,
    })
}

pub(super) fn get_codec_parameter(
    registers: &MmioRegion,
    frames: &[DmaFrame; 2],
    corb_entries: usize,
    rirb_entries: usize,
    codec_address: u8,
    node_id: u8,
    parameter: u8,
) -> Result<u32, Error> {
    issue_codec_command(
        registers,
        frames,
        corb_entries,
        rirb_entries,
        codec_address,
        node_id,
        HDA_CODEC_GET_PARAMETER,
        u32::from(parameter),
    )
}

fn find_audio_function_group(
    registers: &MmioRegion,
    frames: &[DmaFrame; 2],
    corb_entries: usize,
    rirb_entries: usize,
    codec_address: u8,
    nodes: NodeRange,
) -> Result<u8, Error> {
    for node in nodes.start as usize..nodes.end {
        let function_type = get_codec_parameter(
            registers,
            frames,
            corb_entries,
            rirb_entries,
            codec_address,
            node as u8,
            HDA_PARAMETER_FUNCTION_TYPE,
        )?;
        if function_type & 0xFF == HDA_FUNCTION_GROUP_AUDIO {
            return Ok(node as u8);
        }
    }
    Err(Error::NoAudioFunctionGroup)
}

fn decode_node_range(value: u32) -> Result<NodeRange, Error> {
    let start = (value & 0xFF) as usize;
    let count = ((value >> 16) & 0xFF) as usize;
    let end = start
        .checked_add(count)
        .filter(|end| start != 0 && count != 0 && *end <= HDA_NODE_ID_COUNT)
        .ok_or(Error::InvalidCodecNodeRange)?;
    Ok(NodeRange {
        start: start as u8,
        end,
    })
}
