use os_abi::{
    SOCKET_ADDRESS_FAMILY_IPV4, SOCKET_ADDRESS_VERSION, SOCKET_MAX_DATAGRAM_BYTES,
    SOCKET_PROTOCOL_TCP, SOCKET_PROTOCOL_UDP, SocketAddressV4, error as abi_error,
};

const SOCKET_ADDRESS_SIZE: usize = core::mem::size_of::<SocketAddressV4>();

pub(crate) fn syscall_open(protocol: u64) -> u64 {
    let Some(process_id) = crate::scheduler::current_user_process_id() else {
        return errno(abi_error::FAULT);
    };
    match protocol {
        SOCKET_PROTOCOL_UDP => match crate::network_runtime::udp_socket_open(process_id) {
            Ok(handle) => handle,
            Err(error) => errno(network_error(error)),
        },
        SOCKET_PROTOCOL_TCP => match crate::network_runtime::tcp_socket_open(process_id) {
            Ok(handle) => handle,
            Err(error) => errno(network_error(error)),
        },
        _ => errno(abi_error::NOT_IMPLEMENTED),
    }
}

pub(crate) fn syscall_bind(handle: u64, user_address: u64) -> u64 {
    let Some(process_id) = crate::scheduler::current_user_process_id() else {
        return errno(abi_error::FAULT);
    };
    let address = match read_address(user_address) {
        Ok(address) => address,
        Err(error) => return errno(error),
    };
    if address.port() == 0 {
        return errno(abi_error::INVALID_ARGUMENT);
    }
    match crate::network_runtime::udp_socket_bind(
        process_id,
        handle,
        address.address,
        address.port(),
    ) {
        Ok(()) => 0,
        Err(error) => errno(network_error(error)),
    }
}

pub(crate) fn syscall_send_to(
    handle: u64,
    user_address: u64,
    user_payload: u64,
    payload_length: u64,
) -> u64 {
    let Some(process_id) = crate::scheduler::current_user_process_id() else {
        return errno(abi_error::FAULT);
    };
    let Ok(payload_length) = usize::try_from(payload_length) else {
        return errno(abi_error::INVALID_ARGUMENT);
    };
    if payload_length > SOCKET_MAX_DATAGRAM_BYTES {
        return errno(abi_error::MESSAGE_TOO_LARGE);
    }
    let address = match read_address(user_address) {
        Ok(address) => address,
        Err(error) => return errno(error),
    };
    if address.port() == 0 {
        return errno(abi_error::INVALID_ARGUMENT);
    }
    let mut payload = [0; SOCKET_MAX_DATAGRAM_BYTES];
    if crate::scheduler::copy_from_current_user(user_payload, &mut payload[..payload_length])
        .is_err()
    {
        return errno(abi_error::FAULT);
    }
    match crate::network_runtime::udp_socket_send_to(
        process_id,
        handle,
        address.address,
        address.port(),
        &payload[..payload_length],
        crate::scheduler::cpu_ticks()[0],
    ) {
        Ok(crate::network_runtime::UdpSendResult::Sent) => payload_length as u64,
        Ok(crate::network_runtime::UdpSendResult::NeighborResolutionPending { .. }) => {
            errno(abi_error::WOULD_BLOCK)
        }
        Err(error) => errno(network_error(error)),
    }
}

pub(crate) fn syscall_receive_from(
    handle: u64,
    user_address: u64,
    user_payload: u64,
    payload_capacity: u64,
    user_actual_length: u64,
) -> u64 {
    let Some(process_id) = crate::scheduler::current_user_process_id() else {
        return errno(abi_error::FAULT);
    };
    let Ok(payload_capacity) = usize::try_from(payload_capacity) else {
        return errno(abi_error::INVALID_ARGUMENT);
    };
    if payload_capacity > SOCKET_MAX_DATAGRAM_BYTES {
        return errno(abi_error::INVALID_ARGUMENT);
    }
    if let Err(error) = read_address(user_address) {
        return errno(error);
    }
    let datagram = match crate::network_runtime::udp_socket_receive(process_id, handle) {
        Ok(Some(datagram)) => datagram,
        Ok(None) => return errno(abi_error::WOULD_BLOCK),
        Err(error) => return errno(network_error(error)),
    };
    let payload = datagram.payload();
    let actual_length = (payload.len() as u64).to_le_bytes();
    if payload.len() > payload_capacity {
        if crate::scheduler::copy_to_current_user(user_actual_length, &actual_length).is_err() {
            return errno(abi_error::FAULT);
        }
        return errno(abi_error::MESSAGE_TOO_LARGE);
    }

    let source = SocketAddressV4::new(datagram.source_ip, datagram.source_port);
    let source_bytes = encode_address(source);
    if crate::scheduler::copy_to_current_user(user_address, &source_bytes).is_err()
        || crate::scheduler::copy_to_current_user(user_payload, payload).is_err()
        || crate::scheduler::copy_to_current_user(user_actual_length, &actual_length).is_err()
    {
        return errno(abi_error::FAULT);
    }
    payload.len() as u64
}

pub(crate) fn syscall_close(handle: u64) -> u64 {
    let Some(process_id) = crate::scheduler::current_user_process_id() else {
        return errno(abi_error::FAULT);
    };
    match crate::network_runtime::tcp_socket_close(
        process_id,
        handle,
        crate::scheduler::cpu_ticks()[0],
    ) {
        Ok(()) => 0,
        Err(crate::network_runtime::Error::Socket(
            os_kernel::network::UdpSocketError::InvalidHandle,
        )) => match crate::network_runtime::udp_socket_close(process_id, handle) {
            Ok(()) => 0,
            Err(error) => errno(network_error(error)),
        },
        Err(error) => errno(network_error(error)),
    }
}

pub(crate) fn syscall_tcp_connect(handle: u64, user_address: u64) -> u64 {
    let Some(process_id) = crate::scheduler::current_user_process_id() else {
        return errno(abi_error::FAULT);
    };
    let address = match read_address(user_address) {
        Ok(address) => address,
        Err(error) => return errno(error),
    };
    if address.port() == 0 {
        return errno(abi_error::INVALID_ARGUMENT);
    }
    match crate::network_runtime::tcp_socket_connect(
        process_id,
        handle,
        address.address,
        address.port(),
        crate::scheduler::cpu_ticks()[0],
    ) {
        Ok(crate::network_runtime::TcpConnectResult::Connected) => 0,
        Ok(crate::network_runtime::TcpConnectResult::Pending) => errno(abi_error::WOULD_BLOCK),
        Err(error) => errno(network_error(error)),
    }
}

pub(crate) fn syscall_tcp_send(handle: u64, user_payload: u64, payload_length: u64) -> u64 {
    let Some(process_id) = crate::scheduler::current_user_process_id() else {
        return errno(abi_error::FAULT);
    };
    let Ok(payload_length) = usize::try_from(payload_length) else {
        return errno(abi_error::INVALID_ARGUMENT);
    };
    if payload_length == 0 || payload_length > os_abi::SOCKET_MAX_DATAGRAM_BYTES {
        return errno(abi_error::INVALID_ARGUMENT);
    }
    let mut payload = [0; SOCKET_MAX_DATAGRAM_BYTES];
    if crate::scheduler::copy_from_current_user(user_payload, &mut payload[..payload_length])
        .is_err()
    {
        return errno(abi_error::FAULT);
    }
    match crate::network_runtime::tcp_socket_send(
        process_id,
        handle,
        &payload[..payload_length],
        crate::scheduler::cpu_ticks()[0],
    ) {
        Ok(length) => length as u64,
        Err(error) => errno(network_error(error)),
    }
}

pub(crate) fn syscall_tcp_receive(handle: u64, user_payload: u64, payload_capacity: u64) -> u64 {
    let Some(process_id) = crate::scheduler::current_user_process_id() else {
        return errno(abi_error::FAULT);
    };
    let Ok(payload_capacity) = usize::try_from(payload_capacity) else {
        return errno(abi_error::INVALID_ARGUMENT);
    };
    if payload_capacity > os_abi::SOCKET_MAX_DATAGRAM_BYTES {
        return errno(abi_error::INVALID_ARGUMENT);
    }
    match crate::network_runtime::tcp_socket_receive(process_id, handle) {
        Ok(Some(message)) => {
            let payload = message.payload();
            if payload.len() > payload_capacity {
                return errno(abi_error::MESSAGE_TOO_LARGE);
            }
            if crate::scheduler::copy_to_current_user(user_payload, payload).is_err() {
                return errno(abi_error::FAULT);
            }
            payload.len() as u64
        }
        Ok(None) => errno(abi_error::WOULD_BLOCK),
        Err(error) => errno(network_error(error)),
    }
}

pub(crate) fn syscall_dns_resolve(user_name: u64, name_length: u64, user_output: u64) -> u64 {
    let Ok(name_length) = usize::try_from(name_length) else {
        return errno(abi_error::INVALID_ARGUMENT);
    };
    if name_length == 0 || name_length > os_kernel::network::DNS_MAX_NAME_LENGTH {
        return errno(abi_error::INVALID_ARGUMENT);
    }
    let mut name_bytes = [0; os_kernel::network::DNS_MAX_NAME_LENGTH];
    if crate::scheduler::copy_from_current_user(user_name, &mut name_bytes[..name_length]).is_err()
    {
        return errno(abi_error::FAULT);
    }
    let Ok(name) = core::str::from_utf8(&name_bytes[..name_length]) else {
        return errno(abi_error::INVALID_ARGUMENT);
    };
    match crate::network_runtime::dns_resolve(name) {
        Ok(address) => {
            if crate::scheduler::copy_to_current_user(user_output, &address).is_err() {
                errno(abi_error::FAULT)
            } else {
                4
            }
        }
        Err(error) => errno(network_error(error)),
    }
}

pub(crate) fn close_process(process_id: u64) -> Result<(), crate::network_runtime::Error> {
    crate::network_runtime::tcp_socket_close_process(process_id);
    crate::network_runtime::udp_socket_close_process(process_id)
}

fn read_address(user_address: u64) -> Result<SocketAddressV4, i64> {
    let mut bytes = [0; SOCKET_ADDRESS_SIZE];
    crate::scheduler::copy_from_current_user(user_address, &mut bytes)
        .map_err(|_| abi_error::FAULT)?;
    let size = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
    let version = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
    let family = u16::from_le_bytes([bytes[8], bytes[9]]);
    if usize::try_from(size).ok() != Some(SOCKET_ADDRESS_SIZE)
        || family != SOCKET_ADDRESS_FAMILY_IPV4
    {
        return Err(abi_error::INVALID_ARGUMENT);
    }
    if version != SOCKET_ADDRESS_VERSION {
        return Err(abi_error::NOT_IMPLEMENTED);
    }
    Ok(SocketAddressV4::new(
        [bytes[12], bytes[13], bytes[14], bytes[15]],
        u16::from_be_bytes([bytes[10], bytes[11]]),
    ))
}

fn encode_address(address: SocketAddressV4) -> [u8; SOCKET_ADDRESS_SIZE] {
    let mut bytes = [0; SOCKET_ADDRESS_SIZE];
    bytes[0..4].copy_from_slice(&address.size.to_le_bytes());
    bytes[4..8].copy_from_slice(&address.version.to_le_bytes());
    bytes[8..10].copy_from_slice(&address.family.to_le_bytes());
    bytes[10..12].copy_from_slice(&address.port_be);
    bytes[12..16].copy_from_slice(&address.address);
    bytes
}

fn network_error(error: crate::network_runtime::Error) -> i64 {
    use crate::network_runtime::Error as RuntimeError;
    use os_kernel::network::{Error as NetworkError, UdpSocketError};

    match error {
        RuntimeError::NotInitialized | RuntimeError::NotOnline => abi_error::NO_DEVICE,
        RuntimeError::InvalidSocketAddress => abi_error::INVALID_ARGUMENT,
        RuntimeError::InvalidDnsName => abi_error::INVALID_ARGUMENT,
        RuntimeError::DnsTimeout => abi_error::WOULD_BLOCK,
        RuntimeError::UdpPayloadTooLarge => abi_error::MESSAGE_TOO_LARGE,
        RuntimeError::Endpoint(NetworkError::InvalidUdpEndpoint) => abi_error::INVALID_ARGUMENT,
        RuntimeError::Endpoint(NetworkError::UdpPortInUse) => abi_error::BUSY,
        RuntimeError::Endpoint(NetworkError::UdpEndpointTableFull) => {
            abi_error::TOO_MANY_OPEN_FILES
        }
        RuntimeError::Endpoint(_) => abi_error::IO,
        RuntimeError::Socket(UdpSocketError::InvalidOwner | UdpSocketError::InvalidHandle) => {
            abi_error::BAD_DESCRIPTOR
        }
        RuntimeError::Socket(UdpSocketError::TableFull) => abi_error::TOO_MANY_OPEN_FILES,
        RuntimeError::Socket(UdpSocketError::AlreadyBound) => abi_error::BUSY,
        RuntimeError::Socket(UdpSocketError::NotBound) => abi_error::INVALID_ARGUMENT,
        RuntimeError::Device(_) | RuntimeError::Packet => abi_error::IO,
        RuntimeError::AlreadyInitialized
        | RuntimeError::NoDhcpTransaction
        | RuntimeError::DhcpAlreadyActive
        | RuntimeError::DhcpTransactionMismatch => abi_error::IO,
    }
}

const fn errno(code: i64) -> u64 {
    code as u64
}
