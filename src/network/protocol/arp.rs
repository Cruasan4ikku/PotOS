use super::ethernet::{EthernetFrame, parse_ethernet_frame};
use super::ipv4::parse_ipv4_packet;
use super::{
    ARP_CACHE_CAPACITY, ARP_CACHE_LIFETIME_TICKS, ARP_PACKET_LENGTH, ETHERNET_HEADER_LENGTH,
    ETHERNET_MIN_FRAME_LENGTH, Error, read_u16, write_u16,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ArpOperation {
    Request,
    Reply,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ArpPacket {
    pub operation: ArpOperation,
    pub sender_mac: [u8; 6],
    pub sender_ip: [u8; 4],
    pub target_mac: [u8; 6],
    pub target_ip: [u8; 4],
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Ipv4Config {
    address: [u8; 4],
    prefix_length: u8,
    gateway: [u8; 4],
}

impl Ipv4Config {
    pub fn new(address: [u8; 4], prefix_length: u8, gateway: [u8; 4]) -> Result<Self, Error> {
        if !(1..=30).contains(&prefix_length)
            || !is_ipv4_unicast_host(address, prefix_length)
            || !is_ipv4_unicast_host(gateway, prefix_length)
            || address == gateway
            || !same_subnet(address, gateway, prefix_length)
        {
            return Err(Error::InvalidIpv4Configuration);
        }
        Ok(Self {
            address,
            prefix_length,
            gateway,
        })
    }

    pub fn address(&self) -> [u8; 4] {
        self.address
    }

    pub fn prefix_length(&self) -> u8 {
        self.prefix_length
    }

    pub fn gateway(&self) -> [u8; 4] {
        self.gateway
    }

    pub fn contains(&self, address: [u8; 4]) -> bool {
        same_subnet(self.address, address, self.prefix_length)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct ArpCacheEntry {
    address: [u8; 4],
    mac: [u8; 6],
    expires_at: u64,
    occupied: bool,
}

impl ArpCacheEntry {
    const EMPTY: Self = Self {
        address: [0; 4],
        mac: [0; 6],
        expires_at: 0,
        occupied: false,
    };
}

#[derive(Clone, Copy)]
pub struct ArpCache {
    entries: [ArpCacheEntry; ARP_CACHE_CAPACITY],
    replacement_index: usize,
}

impl ArpCache {
    pub const fn new() -> Self {
        Self {
            entries: [ArpCacheEntry::EMPTY; ARP_CACHE_CAPACITY],
            replacement_index: 0,
        }
    }

    pub fn learn(&mut self, address: [u8; 4], mac: [u8; 6], now: u64) -> bool {
        if !is_ipv4_unicast(address) || !is_unicast_mac(mac) {
            return false;
        }
        let expires_at = now.saturating_add(ARP_CACHE_LIFETIME_TICKS);
        if let Some(entry) = self
            .entries
            .iter_mut()
            .find(|entry| entry.occupied && entry.address == address)
        {
            entry.mac = mac;
            entry.expires_at = expires_at;
            return true;
        }
        if let Some(entry) = self
            .entries
            .iter_mut()
            .find(|entry| !entry.occupied || now >= entry.expires_at)
        {
            *entry = ArpCacheEntry {
                address,
                mac,
                expires_at,
                occupied: true,
            };
            return true;
        }

        self.entries[self.replacement_index] = ArpCacheEntry {
            address,
            mac,
            expires_at,
            occupied: true,
        };
        self.replacement_index = (self.replacement_index + 1) % ARP_CACHE_CAPACITY;
        true
    }

    pub fn lookup(&mut self, address: [u8; 4], now: u64) -> Option<[u8; 6]> {
        let entry = self
            .entries
            .iter_mut()
            .find(|entry| entry.occupied && entry.address == address)?;
        if now >= entry.expires_at {
            *entry = ArpCacheEntry::EMPTY;
            None
        } else {
            Some(entry.mac)
        }
    }

    pub fn len(&mut self, now: u64) -> usize {
        let mut count = 0;
        for entry in &mut self.entries {
            if entry.occupied && now >= entry.expires_at {
                *entry = ArpCacheEntry::EMPTY;
            }
            count += usize::from(entry.occupied);
        }
        count
    }

    pub fn clear(&mut self) {
        self.entries.fill(ArpCacheEntry::EMPTY);
        self.replacement_index = 0;
    }
}

impl Default for ArpCache {
    fn default() -> Self {
        Self::new()
    }
}

pub struct NetworkService {
    config: Ipv4Config,
    pub(super) arp_cache: ArpCache,
    dropped_frames: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NeighborResolution {
    Cached {
        next_hop: [u8; 4],
        mac: [u8; 6],
    },
    ArpRequest {
        next_hop: [u8; 4],
        frame_length: usize,
    },
}

impl NetworkService {
    pub const fn new(config: Ipv4Config) -> Self {
        Self {
            config,
            arp_cache: ArpCache::new(),
            dropped_frames: 0,
        }
    }

    pub fn config(&self) -> Ipv4Config {
        self.config
    }

    pub fn set_config(&mut self, config: Ipv4Config) {
        self.config = config;
        self.arp_cache.clear();
    }

    pub fn arp_cache_len(&mut self, now: u64) -> usize {
        self.arp_cache.len(now)
    }

    pub fn arp_lookup(&mut self, address: [u8; 4], now: u64) -> Option<[u8; 6]> {
        self.arp_cache.lookup(address, now)
    }

    pub fn resolve_next_hop(
        &mut self,
        destination: [u8; 4],
        local_mac: [u8; 6],
        now: u64,
        request_frame: &mut [u8; ETHERNET_MIN_FRAME_LENGTH],
    ) -> Result<NeighborResolution, Error> {
        if !is_ipv4_unicast(destination) {
            return Err(Error::InvalidIpv4Configuration);
        }
        if destination == self.config.address {
            return Ok(NeighborResolution::Cached {
                next_hop: destination,
                mac: local_mac,
            });
        }
        let next_hop = if self.config.contains(destination) {
            if !is_ipv4_unicast_host(destination, self.config.prefix_length) {
                return Err(Error::InvalidIpv4Configuration);
            }
            destination
        } else {
            self.config.gateway
        };
        if let Some(mac) = self.arp_cache.lookup(next_hop, now) {
            return Ok(NeighborResolution::Cached { next_hop, mac });
        }
        let frame_length =
            build_arp_request_frame(request_frame, local_mac, self.config.address, next_hop)?;
        Ok(NeighborResolution::ArpRequest {
            next_hop,
            frame_length,
        })
    }

    pub fn dropped_frames(&self) -> u64 {
        self.dropped_frames
    }

    pub fn record_dropped_frame(&mut self) {
        self.dropped_frames = self.dropped_frames.saturating_add(1);
    }

    pub fn learn_ipv4_neighbor(&mut self, address: [u8; 4], mac: [u8; 6], now: u64) {
        if address != self.config.address
            && self.config.contains(address)
            && is_ipv4_unicast_host(address, self.config.prefix_length)
        {
            self.arp_cache.learn(address, mac, now);
        }
    }

    pub fn process_frame(
        &mut self,
        frame: &[u8],
        local_mac: [u8; 6],
        now: u64,
        response: &mut [u8; ETHERNET_MIN_FRAME_LENGTH],
    ) -> Result<Option<usize>, Error> {
        let ethernet = match parse_ethernet_frame(frame) {
            Ok(frame) => frame,
            Err(_) => {
                self.record_dropped_frame();
                return Ok(None);
            }
        };
        match ethernet.ether_type {
            0x0806 => self.process_arp(ethernet, local_mac, now, response),
            0x0800 => {
                let ipv4 = match parse_ipv4_packet(ethernet.payload) {
                    Ok(packet) => packet,
                    Err(_) => {
                        self.record_dropped_frame();
                        return Ok(None);
                    }
                };
                self.learn_ipv4_neighbor(ipv4.source, ethernet.source, now);
                self.record_dropped_frame();
                Ok(None)
            }
            _ => {
                self.record_dropped_frame();
                Ok(None)
            }
        }
    }

    fn process_arp(
        &mut self,
        ethernet: EthernetFrame<'_>,
        local_mac: [u8; 6],
        now: u64,
        response: &mut [u8; ETHERNET_MIN_FRAME_LENGTH],
    ) -> Result<Option<usize>, Error> {
        let arp = match parse_arp_packet(ethernet.payload) {
            Ok(packet) => packet,
            Err(_) => {
                self.record_dropped_frame();
                return Ok(None);
            }
        };
        if ethernet.source != arp.sender_mac
            || !is_unicast_mac(arp.sender_mac)
            || (arp.sender_ip != [0; 4]
                && !is_ipv4_unicast_host(arp.sender_ip, self.config.prefix_length))
        {
            self.record_dropped_frame();
            return Ok(None);
        }
        if arp.operation == ArpOperation::Reply
            && (arp.target_ip != self.config.address || arp.target_mac != local_mac)
        {
            self.record_dropped_frame();
            return Ok(None);
        }
        if arp.sender_ip != [0; 4]
            && arp.sender_ip != self.config.address
            && self.config.contains(arp.sender_ip)
        {
            self.arp_cache.learn(arp.sender_ip, arp.sender_mac, now);
        }
        if arp.operation == ArpOperation::Request && arp.target_ip == self.config.address {
            let response_length = build_arp_reply_frame(
                response,
                local_mac,
                self.config.address,
                arp.sender_mac,
                arp.sender_ip,
            )?;
            return Ok(Some(response_length));
        }
        Ok(None)
    }
}

pub(super) fn is_ipv4_unicast(address: [u8; 4]) -> bool {
    let first = address[0];
    first != 0 && first != 127 && first < 224 && address != [255; 4]
}

pub(super) fn is_ipv4_unicast_host(address: [u8; 4], prefix_length: u8) -> bool {
    if !is_ipv4_unicast(address) {
        return false;
    }
    let host_mask = (1u32 << (32 - prefix_length)) - 1;
    let host_part = u32::from_be_bytes(address) & host_mask;
    host_part != 0 && host_part != host_mask
}

fn same_subnet(left: [u8; 4], right: [u8; 4], prefix_length: u8) -> bool {
    let mask = u32::MAX << (32 - prefix_length);
    u32::from_be_bytes(left) & mask == u32::from_be_bytes(right) & mask
}

fn is_unicast_mac(mac: [u8; 6]) -> bool {
    mac != [0; 6] && mac[0] & 1 == 0
}

pub fn parse_arp_packet(packet: &[u8]) -> Result<ArpPacket, Error> {
    if packet.len() < ARP_PACKET_LENGTH
        || read_u16(packet, 0) != 1
        || read_u16(packet, 2) != 0x0800
        || packet[4] != 6
        || packet[5] != 4
    {
        return Err(Error::InvalidArpPacket);
    }

    let operation = match read_u16(packet, 6) {
        1 => ArpOperation::Request,
        2 => ArpOperation::Reply,
        _ => return Err(Error::UnsupportedArpOperation),
    };
    let mut sender_mac = [0; 6];
    let mut sender_ip = [0; 4];
    let mut target_mac = [0; 6];
    let mut target_ip = [0; 4];
    sender_mac.copy_from_slice(&packet[8..14]);
    sender_ip.copy_from_slice(&packet[14..18]);
    target_mac.copy_from_slice(&packet[18..24]);
    target_ip.copy_from_slice(&packet[24..28]);
    Ok(ArpPacket {
        operation,
        sender_mac,
        sender_ip,
        target_mac,
        target_ip,
    })
}

pub fn build_arp_request_frame(
    output: &mut [u8],
    sender_mac: [u8; 6],
    sender_ip: [u8; 4],
    target_ip: [u8; 4],
) -> Result<usize, Error> {
    build_arp_frame(
        output,
        ArpOperation::Request,
        sender_mac,
        sender_ip,
        [0; 6],
        target_ip,
    )
}

pub fn build_arp_reply_frame(
    output: &mut [u8],
    sender_mac: [u8; 6],
    sender_ip: [u8; 4],
    target_mac: [u8; 6],
    target_ip: [u8; 4],
) -> Result<usize, Error> {
    build_arp_frame(
        output,
        ArpOperation::Reply,
        sender_mac,
        sender_ip,
        target_mac,
        target_ip,
    )
}

fn build_arp_frame(
    output: &mut [u8],
    operation: ArpOperation,
    sender_mac: [u8; 6],
    sender_ip: [u8; 4],
    target_mac: [u8; 6],
    target_ip: [u8; 4],
) -> Result<usize, Error> {
    if output.len() < ETHERNET_MIN_FRAME_LENGTH {
        return Err(Error::OutputTooSmall);
    }
    output[..ETHERNET_MIN_FRAME_LENGTH].fill(0);
    if operation == ArpOperation::Request {
        output[..6].fill(0xFF);
    } else {
        output[..6].copy_from_slice(&target_mac);
    }
    output[6..12].copy_from_slice(&sender_mac);
    write_u16(output, 12, 0x0806);
    let arp = &mut output[ETHERNET_HEADER_LENGTH..ETHERNET_HEADER_LENGTH + ARP_PACKET_LENGTH];
    write_u16(arp, 0, 1);
    write_u16(arp, 2, 0x0800);
    arp[4] = 6;
    arp[5] = 4;
    write_u16(
        arp,
        6,
        match operation {
            ArpOperation::Request => 1,
            ArpOperation::Reply => 2,
        },
    );
    arp[8..14].copy_from_slice(&sender_mac);
    arp[14..18].copy_from_slice(&sender_ip);
    arp[18..24].copy_from_slice(&target_mac);
    arp[24..28].copy_from_slice(&target_ip);
    Ok(ETHERNET_MIN_FRAME_LENGTH)
}
