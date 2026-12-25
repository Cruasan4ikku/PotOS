const ETHERNET_HEADER_LENGTH: usize = 14;
const IPV4_MIN_HEADER_LENGTH: usize = 20;
const IPV4_MAX_PACKET_LENGTH: usize = 1500;
const ETHERNET_MIN_FRAME_LENGTH: usize = 60;
const ARP_PACKET_LENGTH: usize = 28;
const ARP_CACHE_CAPACITY: usize = 8;
const ARP_CACHE_LIFETIME_TICKS: u64 = 3_000;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    TruncatedEthernetFrame,
    InvalidIpv4Version,
    InvalidIpv4HeaderLength,
    InvalidIpv4TotalLength,
    InvalidIpv4Checksum,
    FragmentedIpv4Packet,
    UnsupportedIpv4Protocol,
    InvalidUdpLength,
    InvalidUdpChecksum,
    InvalidDhcpMessage,
    InvalidDhcpOptions,
    InvalidUdpEndpoint,
    UdpPortInUse,
    UdpEndpointTableFull,
    InvalidArpPacket,
    UnsupportedArpOperation,
    InvalidIpv4Configuration,
    PacketTooLarge,
    OutputTooSmall,
    InvalidDnsName,
    InvalidDnsMessage,
    InvalidHttpMessage,
}

#[path = "protocol/arp.rs"]
mod arp;
#[path = "protocol/dhcp.rs"]
mod dhcp;
#[path = "protocol/ethernet.rs"]
mod ethernet;
#[path = "protocol/ipv4.rs"]
mod ipv4;

pub use arp::{
    ArpCache, ArpOperation, ArpPacket, Ipv4Config, NeighborResolution, NetworkService,
    build_arp_reply_frame, build_arp_request_frame, parse_arp_packet,
};
use arp::{is_ipv4_unicast, is_ipv4_unicast_host};
pub use ethernet::{EthernetFrame, parse_ethernet_frame};
pub use ipv4::{Ipv4Packet, parse_ipv4_packet};
#[path = "protocol/dns.rs"]
mod dns;
#[path = "protocol/http.rs"]
mod http;
#[path = "protocol/tcp.rs"]
mod tcp;
#[path = "protocol/udp.rs"]
mod udp;

pub use dhcp::{
    DhcpMessage, DhcpMessageType, build_dhcp_discover_frame, build_dhcp_request_frame,
    parse_dhcp_message,
};
pub use dns::{DNS_MAX_NAME_LENGTH, DNS_MAX_QUERY_LENGTH, build_dns_query, parse_dns_response};
pub use http::{HTTP_MAX_RESPONSE_LENGTH, HttpResponse, parse_http_response};
pub use tcp::{
    TCP_FLAG_ACK, TCP_FLAG_FIN, TCP_FLAG_RST, TCP_FLAG_SYN, TCP_MAX_PAYLOAD_LENGTH, TcpConnection,
    TcpReceiveMessage, TcpSegment, TcpSocketTable, TcpState, build_tcp_ipv4_frame,
    parse_tcp_segment,
};
pub use udp::{
    ReceivedUdpDatagram, UDP_MAX_PAYLOAD_LENGTH, UdpDatagram, UdpDispatchResult, UdpEndpointTable,
    UdpSocketError, UdpSocketTable, build_udp_ipv4_frame, parse_udp_datagram,
};

fn checksum(bytes: &[u8]) -> u16 {
    !fold_sum(add_words(0, bytes))
}

fn add_words(mut sum: u32, bytes: &[u8]) -> u32 {
    let mut chunks = bytes.chunks_exact(2);
    for pair in &mut chunks {
        sum += u32::from(u16::from_be_bytes([pair[0], pair[1]]));
    }
    if let Some(byte) = chunks.remainder().first() {
        sum += u32::from(*byte) << 8;
    }
    sum
}

fn fold_sum(mut sum: u32) -> u16 {
    while sum >> 16 != 0 {
        sum = (sum & 0xFFFF) + (sum >> 16);
    }
    sum as u16
}

fn read_u16(bytes: &[u8], offset: usize) -> u16 {
    u16::from_be_bytes([bytes[offset], bytes[offset + 1]])
}

fn write_u16(bytes: &mut [u8], offset: usize, value: u16) {
    bytes[offset..offset + 2].copy_from_slice(&value.to_be_bytes());
}

#[cfg(test)]
#[path = "protocol/tests.rs"]
mod tests;
