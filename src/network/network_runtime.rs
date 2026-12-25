use core::cell::UnsafeCell;
use core::ops::{Deref, DerefMut};
use core::sync::atomic::{AtomicBool, Ordering};

use os_kernel::network::{
    self, DhcpMessage, Ipv4Config, NeighborResolution, NetworkService, ReceivedUdpDatagram,
    TcpSocketTable, TcpState, UdpDispatchResult, UdpEndpointTable, UdpSocketError, UdpSocketTable,
};

const DHCP_QUEUE_CAPACITY: usize = 4;
pub(crate) const MAX_FRAMES_PER_WORKER_PASS: usize = 8;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Status {
    pub online: bool,
    pub config: Ipv4Config,
    pub arp_entries: usize,
    pub dropped_frames: u64,
}

#[derive(Debug)]
pub(crate) enum Error {
    AlreadyInitialized,
    NotInitialized,
    NotOnline,
    NoDhcpTransaction,
    DhcpAlreadyActive,
    DhcpTransactionMismatch,
    UdpPayloadTooLarge,
    InvalidSocketAddress,
    InvalidDnsName,
    DnsTimeout,
    Endpoint(network::Error),
    Socket(UdpSocketError),
    Device(crate::virtio_net::Error),
    Packet,
}

pub(crate) enum UdpSendResult {
    Sent,
    NeighborResolutionPending { next_hop: [u8; 4] },
}

pub(crate) enum TcpConnectResult {
    Pending,
    Connected,
}

pub(crate) struct DnsResolveStart {
    pub handle: u64,
    pub transaction_id: u16,
}

struct DhcpMailbox {
    messages: [Option<DhcpMessage>; DHCP_QUEUE_CAPACITY],
    head: usize,
    tail: usize,
    length: usize,
}

impl DhcpMailbox {
    const fn new() -> Self {
        Self {
            messages: [None; DHCP_QUEUE_CAPACITY],
            head: 0,
            tail: 0,
            length: 0,
        }
    }

    fn push(&mut self, message: DhcpMessage) -> bool {
        if self.length == DHCP_QUEUE_CAPACITY {
            return false;
        }
        self.messages[self.tail] = Some(message);
        self.tail = (self.tail + 1) % DHCP_QUEUE_CAPACITY;
        self.length += 1;
        true
    }

    fn pop(&mut self) -> Option<DhcpMessage> {
        if self.length == 0 {
            return None;
        }
        let message = self.messages[self.head].take();
        self.head = (self.head + 1) % DHCP_QUEUE_CAPACITY;
        self.length -= 1;
        message
    }
}

struct DhcpTransaction {
    transaction_id: u32,
    client_mac: [u8; 6],
    mailbox: DhcpMailbox,
}

pub(super) struct State {
    initialized: bool,
    online: bool,
    device: Option<crate::virtio_net::VirtioNet>,
    service: Option<NetworkService>,
    udp_endpoints: UdpEndpointTable,
    udp_sockets: UdpSocketTable,
    tcp_sockets: TcpSocketTable,
    dhcp: Option<DhcpTransaction>,
}

impl State {
    const fn new() -> Self {
        Self {
            initialized: false,
            online: false,
            device: None,
            service: None,
            udp_endpoints: UdpEndpointTable::new(),
            udp_sockets: UdpSocketTable::new(),
            tcp_sockets: TcpSocketTable::new(),
            dhcp: None,
        }
    }
}

struct NetworkRuntime {
    locked: AtomicBool,
    state: UnsafeCell<State>,
}

// SAFETY: the lock serializes access and disables same-CPU preemption.
unsafe impl Sync for NetworkRuntime {}

impl NetworkRuntime {
    const fn new() -> Self {
        Self {
            locked: AtomicBool::new(false),
            state: UnsafeCell::new(State::new()),
        }
    }

    fn lock(&'static self) -> StateGuard {
        let interrupts_enabled = crate::arch::x86_64::disable_interrupts();
        while self
            .locked
            .compare_exchange_weak(false, true, Ordering::Acquire, Ordering::Relaxed)
            .is_err()
        {
            core::hint::spin_loop();
        }
        StateGuard {
            runtime: self,
            interrupts_enabled,
        }
    }
}

struct StateGuard {
    runtime: &'static NetworkRuntime,
    interrupts_enabled: bool,
}

impl Deref for StateGuard {
    type Target = State;

    fn deref(&self) -> &Self::Target {
        unsafe { &*self.runtime.state.get() }
    }
}

impl DerefMut for StateGuard {
    fn deref_mut(&mut self) -> &mut Self::Target {
        unsafe { &mut *self.runtime.state.get() }
    }
}

impl Drop for StateGuard {
    fn drop(&mut self) {
        self.runtime.locked.store(false, Ordering::Release);
        crate::arch::x86_64::restore_interrupts(self.interrupts_enabled);
    }
}

#[path = "network_runtime/dhcp.rs"]
mod dhcp;
#[path = "network_runtime/dispatch.rs"]
mod dispatch;
#[path = "network_runtime/dns.rs"]
mod dns;
#[path = "network_runtime/sockets.rs"]
mod sockets;

pub(crate) use dhcp::{cancel_dhcp, finish_dhcp, send_dhcp_request, start_dhcp, take_dhcp_message};
pub(crate) use dns::{
    dns_resolve, dns_resolve_close, dns_resolve_poll, dns_resolve_retry, dns_resolve_start,
};
pub(crate) use sockets::{
    tcp_socket_close, tcp_socket_close_process, tcp_socket_connect, tcp_socket_open,
    tcp_socket_receive, tcp_socket_send, udp_bind, udp_close, udp_receive, udp_send_to,
    udp_socket_bind, udp_socket_close, udp_socket_close_process, udp_socket_open,
    udp_socket_receive, udp_socket_send_to,
};

static NETWORK_RUNTIME: NetworkRuntime = NetworkRuntime::new();

pub(crate) fn initialize(
    device: Option<crate::virtio_net::VirtioNet>,
    service: NetworkService,
) -> Result<(), Error> {
    let mut state = NETWORK_RUNTIME.lock();
    if state.initialized {
        return Err(Error::AlreadyInitialized);
    }
    state.online = device.is_some();
    state.device = device;
    state.service = Some(service);
    state.initialized = true;
    Ok(())
}

pub(crate) fn status(now: u64) -> Result<Status, Error> {
    let mut state = NETWORK_RUNTIME.lock();
    ensure_initialized(&state)?;
    let online = state.online;
    let service = state.service.as_mut().ok_or(Error::NotInitialized)?;
    Ok(Status {
        online,
        config: service.config(),
        arp_entries: service.arp_cache_len(now),
        dropped_frames: service.dropped_frames(),
    })
}

pub(crate) fn set_config(config: Ipv4Config) -> Result<(), Error> {
    let mut state = NETWORK_RUNTIME.lock();
    ensure_initialized(&state)?;
    state
        .service
        .as_mut()
        .ok_or(Error::NotInitialized)?
        .set_config(config);
    Ok(())
}

pub(crate) fn service_one() -> Result<bool, Error> {
    let mut state = NETWORK_RUNTIME.lock();
    ensure_initialized(&state)?;
    if !state.online {
        return Ok(false);
    }

    let mut frame = [0; 1514];
    let frame_length = match state
        .device
        .as_mut()
        .ok_or(Error::NotOnline)?
        .receive_frame(&mut frame)
    {
        Ok(Some(length)) => length,
        Ok(None) => return Ok(false),
        Err(crate::virtio_net::Error::InvalidFrame | crate::virtio_net::Error::FrameTooLarge) => {
            state
                .service
                .as_mut()
                .ok_or(Error::NotInitialized)?
                .record_dropped_frame();
            return Ok(true);
        }
        Err(error) => {
            state.online = false;
            return Err(Error::Device(error));
        }
    };

    let client = state
        .dhcp
        .as_ref()
        .map(|transaction| (transaction.transaction_id, transaction.client_mac));
    if let Some((transaction_id, client_mac)) = client {
        match dispatch::inspect_dhcp_frame(&frame[..frame_length], transaction_id, client_mac) {
            Ok(Some(message)) => {
                let accepted = state
                    .dhcp
                    .as_mut()
                    .is_some_and(|transaction| transaction.mailbox.push(message));
                if !accepted {
                    state
                        .service
                        .as_mut()
                        .ok_or(Error::NotInitialized)?
                        .record_dropped_frame();
                }
                return Ok(true);
            }
            Err(_) => {
                state
                    .service
                    .as_mut()
                    .ok_or(Error::NotInitialized)?
                    .record_dropped_frame();
                return Ok(true);
            }
            Ok(None) => {}
        }
    }

    let now = crate::scheduler::cpu_ticks()[0];
    if dispatch::dispatch_tcp_frame(&mut state, &frame[..frame_length], now)? {
        return Ok(true);
    }
    if dispatch::dispatch_udp_frame(&mut state, &frame[..frame_length], now)? {
        return Ok(true);
    }

    let local_mac = state.device.as_ref().ok_or(Error::NotOnline)?.mac_address();
    let mut response = [0; 60];
    let response_length = match state
        .service
        .as_mut()
        .ok_or(Error::NotInitialized)?
        .process_frame(&frame[..frame_length], local_mac, now, &mut response)
    {
        Ok(length) => length,
        Err(_) => {
            state.online = false;
            return Err(Error::Packet);
        }
    };
    if let Some(length) = response_length {
        if let Err(error) = state
            .device
            .as_mut()
            .ok_or(Error::NotOnline)?
            .send_frame(&response[..length])
        {
            state.online = false;
            return Err(Error::Device(error));
        }
    }
    Ok(true)
}

pub(crate) fn resolve_next_hop(
    destination: [u8; 4],
    now: u64,
) -> Result<([u8; 4], Option<[u8; 6]>), Error> {
    let mut state = NETWORK_RUNTIME.lock();
    ensure_initialized(&state)?;
    if !state.online {
        return Err(Error::NotOnline);
    }

    let local_mac = state.device.as_ref().ok_or(Error::NotOnline)?.mac_address();
    let mut request = [0; 60];
    let resolution = state
        .service
        .as_mut()
        .ok_or(Error::NotInitialized)?
        .resolve_next_hop(destination, local_mac, now, &mut request)
        .map_err(|_| Error::Packet)?;
    match resolution {
        NeighborResolution::Cached { next_hop, mac } => Ok((next_hop, Some(mac))),
        NeighborResolution::ArpRequest {
            next_hop,
            frame_length,
        } => {
            if let Err(error) = state
                .device
                .as_mut()
                .ok_or(Error::NotOnline)?
                .send_frame(&request[..frame_length])
            {
                state.online = false;
                return Err(Error::Device(error));
            }
            Ok((next_hop, None))
        }
    }
}

pub(crate) fn arp_lookup(address: [u8; 4], now: u64) -> Result<Option<[u8; 6]>, Error> {
    let mut state = NETWORK_RUNTIME.lock();
    ensure_initialized(&state)?;
    Ok(state
        .service
        .as_mut()
        .ok_or(Error::NotInitialized)?
        .arp_lookup(address, now))
}

pub(super) fn ensure_initialized(state: &State) -> Result<(), Error> {
    if state.initialized {
        Ok(())
    } else {
        Err(Error::NotInitialized)
    }
}
