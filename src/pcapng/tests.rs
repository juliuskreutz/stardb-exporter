use super::*;

fn block(block_type: u32, body: &[u8]) -> Vec<u8> {
    let padded = body.len().next_multiple_of(4);
    let total_len = (12 + padded) as u32;
    let mut block = Vec::new();
    block.extend_from_slice(&block_type.to_le_bytes());
    block.extend_from_slice(&total_len.to_le_bytes());
    block.extend_from_slice(body);
    block.resize(8 + padded, 0);
    block.extend_from_slice(&total_len.to_le_bytes());
    block
}

fn section_header() -> Vec<u8> {
    let mut body = 0x1a2b3c4d_u32.to_le_bytes().to_vec();
    body.extend_from_slice(&[1, 0, 0, 0]);
    body.extend_from_slice(&u64::MAX.to_le_bytes());
    block(BLOCK_SECTION_HEADER, &body)
}

fn interface(link: u16, options: &[u8]) -> Vec<u8> {
    let mut body = link.to_le_bytes().to_vec();
    body.extend_from_slice(&[0, 0]);
    body.extend_from_slice(&65536_u32.to_le_bytes());
    body.extend_from_slice(options);
    block(BLOCK_INTERFACE, &body)
}

fn packet(timestamp: u64, data: &[u8]) -> Vec<u8> {
    let mut body = 0_u32.to_le_bytes().to_vec();
    body.extend_from_slice(&((timestamp >> 32) as u32).to_le_bytes());
    body.extend_from_slice(&(timestamp as u32).to_le_bytes());
    body.extend_from_slice(&(data.len() as u32).to_le_bytes());
    body.extend_from_slice(&(data.len() as u32).to_le_bytes());
    body.extend_from_slice(data);
    body.resize(body.len().next_multiple_of(4), 0);
    block(BLOCK_ENHANCED_PACKET, &body)
}

fn pcap_header(magic: u32, link: u32, bytes: fn(u32) -> [u8; 4]) -> Vec<u8> {
    // Magic, version, two unused fields, snap length and link type.
    [magic, 0, 0, 0, 65536, link]
        .into_iter()
        .flat_map(bytes)
        .collect()
}

fn pcap_packet(fraction: u32, data: &[u8], bytes: fn(u32) -> [u8; 4]) -> Vec<u8> {
    let len = data.len() as u32;
    let mut packet: Vec<u8> = [(NOW_MS / 1000) as u32, fraction, len, len]
        .into_iter()
        .flat_map(bytes)
        .collect();
    packet.extend_from_slice(data);
    packet
}

const NOW_MS: u64 = 1_792_265_711_791;

#[test]
fn reads_back_what_the_writer_wrote() {
    let path =
        std::env::temp_dir().join(format!("stardb-roundtrip-{}.pcapng", std::process::id()));
    let mut writer = PcapngWriter::new(path.clone()).unwrap();
    writer
        .write_packet(NOW_MS * 1_000_000, &[1, 2, 3, 4, 5])
        .unwrap();
    writer
        .write_packet((NOW_MS + 1) * 1_000_000, &[6; 8])
        .unwrap();
    drop(writer);

    let capture = read_capture(&std::fs::read(&path).unwrap()).unwrap();
    std::fs::remove_file(&path).unwrap();

    assert!(!capture.truncated);
    assert_eq!(capture.packets.len(), 2);
    assert_eq!(capture.packets[0].data, [1, 2, 3, 4, 5]);
    assert_eq!(capture.packets[0].timestamp_ms, NOW_MS);
    assert_eq!(capture.packets[1].data, [6; 8]);
    assert_eq!(capture.packets[1].timestamp_ms, NOW_MS + 1);
}

#[test]
fn missing_resolution_means_microseconds_unless_written_by_an_old_exporter() {
    let mut file = section_header();
    file.extend(interface(LINK_ETHERNET, &[]));
    file.extend(packet(NOW_MS * 1_000, &[1]));
    file.extend(packet(NOW_MS * 1_000_000, &[2]));

    let capture = read_capture(&file).unwrap();
    assert_eq!(capture.packets[0].timestamp_ms, NOW_MS);
    assert_eq!(capture.packets[1].timestamp_ms, NOW_MS);
}

#[test]
fn raw_ip_gets_an_ethernet_header() {
    let mut file = section_header();
    file.extend(interface(LINK_RAW, &[]));
    file.extend(packet(0, &[0x45, 0, 0, 0]));
    file.extend(packet(0, &[0x60, 0, 0, 0]));

    let capture = read_capture(&file).unwrap();
    assert_eq!(capture.packets[0].data[12..], [0x08, 0x00, 0x45, 0, 0, 0]);
    assert_eq!(capture.packets[1].data[12..], [0x86, 0xdd, 0x60, 0, 0, 0]);
}

#[test]
fn only_udp_on_the_given_ports_matches() {
    let ip = |protocol: u8, source: u16, destination: u16| {
        let mut ip = vec![0x45, 0, 0, 28, 0, 0, 0, 0, 64, protocol, 0, 0];
        ip.extend_from_slice(&[1, 1, 1, 1, 2, 2, 2, 2]);
        ip.extend_from_slice(&source.to_be_bytes());
        ip.extend_from_slice(&destination.to_be_bytes());
        ip.extend_from_slice(&[0, 8, 0, 0]);
        ip
    };
    let ethernet = |ip: Vec<u8>| ethernet_frame(LINK_RAW, &ip).unwrap();
    let wifi = |ip: Vec<u8>| {
        // A QoS data frame, with its two more header bytes.
        let mut frame = vec![0x88];
        frame.resize(26, 0);
        frame.extend_from_slice(&[0xaa, 0xaa, 0x03, 0, 0, 0, 0x08, 0x00]);
        frame.extend_from_slice(&ip);
        frame
    };
    let ports = (22101, 22102);

    assert!(is_udp_on(&ethernet(ip(17, 22101, 5000)), ports));
    assert!(is_udp_on(&ethernet(ip(17, 5000, 22102)), ports));
    assert!(is_udp_on(&wifi(ip(17, 22101, 5000)), ports));
    assert!(!is_udp_on(&ethernet(ip(17, 443, 5000)), ports));
    assert!(!is_udp_on(&ethernet(ip(6, 22101, 5000)), ports));
    assert!(!is_udp_on(&[0x08, 0x00], ports));
    assert!(!is_udp_on(&[], ports));
}

#[test]
fn a_cut_off_file_keeps_what_came_before() {
    let mut file = section_header();
    file.extend(interface(LINK_ETHERNET, &[]));
    file.extend(packet(0, &[1, 2, 3, 4]));
    file.extend(&packet(0, &[5, 6, 7, 8])[..10]);

    let capture = read_capture(&file).unwrap();
    assert!(capture.truncated);
    assert_eq!(capture.packets.len(), 1);
}

#[test]
fn pcap_reads_in_either_byte_order_and_resolution() {
    let millis = (NOW_MS % 1000) as u32;

    for bytes in [u32::to_le_bytes as fn(u32) -> [u8; 4], u32::to_be_bytes] {
        for (magic, units_per_ms) in [(0xa1b2c3d4, 1_000), (0xa1b23c4d, 1_000_000)] {
            let mut file = pcap_header(magic, LINK_ETHERNET.into(), bytes);
            // Packets aren't padded, unlike in a .pcapng.
            file.extend(pcap_packet(millis * units_per_ms, &[1, 2, 3], bytes));
            file.extend(pcap_packet(millis * units_per_ms + 1, &[4; 6], bytes));

            let capture = read_capture(&file).unwrap();
            assert!(!capture.truncated);
            assert_eq!(capture.packets.len(), 2);
            assert_eq!(capture.packets[0].data, [1, 2, 3]);
            assert_eq!(capture.packets[0].timestamp_ms, NOW_MS);
            assert_eq!(capture.packets[1].data, [4; 6]);
            assert_eq!(capture.packets[1].timestamp_ms, NOW_MS);
        }
    }
}

#[test]
fn pcap_goes_by_its_link_type() {
    let read = |link: u32| {
        let mut file = pcap_header(0xa1b2c3d4, link, u32::to_le_bytes);
        file.extend(pcap_packet(0, &[0x45, 0, 0, 0], u32::to_le_bytes));
        read_capture(&file).unwrap()
    };

    // What PCAPdroid writes.
    let raw = read(LINK_RAW.into());
    assert_eq!(raw.packets[0].data[12..], [0x08, 0x00, 0x45, 0, 0, 0]);

    // With the length of the frame checksum in the upper bits.
    let ethernet = read(0x2400_0000 | u32::from(LINK_ETHERNET));
    assert_eq!(ethernet.packets[0].data, [0x45, 0, 0, 0]);

    // Linux cooked, from capturing on any interface.
    let cooked = read(113);
    assert!(cooked.packets.is_empty());
    assert_eq!(cooked.unsupported_links[&113], 1);
}

#[test]
fn a_cut_off_pcap_keeps_what_came_before() {
    let mut file = pcap_header(0xa1b2c3d4, LINK_ETHERNET.into(), u32::to_le_bytes);
    file.extend(pcap_packet(0, &[1, 2, 3, 4], u32::to_le_bytes));
    let packet = pcap_packet(0, &[5, 6, 7, 8], u32::to_le_bytes);

    // In the middle of the packet's header, and of its data.
    for len in [10, 18] {
        let mut file = file.clone();
        file.extend_from_slice(&packet[..len]);

        let capture = read_capture(&file).unwrap();
        assert!(capture.truncated);
        assert_eq!(capture.packets.len(), 1);
    }

    assert!(read_capture(&file[..20]).is_err());
}
