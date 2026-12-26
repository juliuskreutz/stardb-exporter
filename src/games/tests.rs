use super::*;
use crate::pcapng::CapturedPacket;
use base64::prelude::*;

fn stream_of(game: Game, packets: Vec<Packet>, run: &RunHandle) -> PacketStream<'_> {
    let (tx, rx) = mpsc::channel();
    for packet in packets {
        tx.send(packet).unwrap();
    }
    PacketStream::new(game, rx, run, None)
}

#[test]
fn stopping_while_waiting_on_a_packet_is_not_running_out_of_them() {
    let (tx, rx) = mpsc::channel::<Packet>();
    let run = RunHandle::default();
    let mut stream = PacketStream::new(Game::Hsr, rx, &run, None);

    // The way a stop plays out: the flag is set, then the captures exit, all
    // while the stream is past checking the flag and waiting on the channel.
    let stopper = run.clone();
    let captures = thread::spawn(move || {
        thread::sleep(POLL_INTERVAL / 4);
        stopper.stop();
        drop(tx);
    });

    assert!(matches!(stream.next(None), Received::Stopped));
    captures.join().unwrap();
}

#[test]
fn only_hsr_says_the_key_may_not_be_out_yet() {
    let error = ExportError::KeyMissing {
        version: Some(1),
        saw_handshake: true,
    };
    let mentions_key = |game| {
        error
            .report(game)
            .steps
            .iter()
            .any(|step: &String| step.contains("new key isn't out"))
    };
    assert!(mentions_key(Game::Hsr));
    assert!(!mentions_key(Game::Gi));
    assert!(!mentions_key(Game::Zzz));
}

#[test]
fn a_loaded_capture_asks_for_a_new_one_instead_of_another_run() {
    let missing_key = |saw_handshake| ExportError::KeyMissing {
        version: Some(1),
        saw_handshake,
    };
    for error in [
        missing_key(true),
        missing_key(false),
        ExportError::PacketsLost,
        ExportError::CaptureEnded,
    ] {
        let report = error.file_report(Game::Hsr);
        assert!(!report.can_retry && !report.support);
        assert!(report.steps.iter().any(|step| step.contains("new capture")));
        assert!(!report.steps.iter().any(|step| step.contains("Try again")));
    }

    let steps = missing_key(true).file_report(Game::Hsr).steps;
    assert!(steps.last().unwrap().contains("load it again later"));

    let steps = ExportError::SessionSeedMissing.file_report(Game::Hsr).steps;
    assert!(steps.last().unwrap().contains("exporter update"));

    // A new capture doesn't help with the internet being down.
    let steps = ExportError::AchievementIds(String::new())
        .file_report(Game::Hsr)
        .steps;
    assert!(!steps.iter().any(|step| step.contains("new capture")));
}

#[test]
fn the_report_covers_packets_the_sniffer_did_not_get_to() {
    let udp = |source: u16, timestamp_ms: u64| {
        let mut data = vec![0; 12];
        data.extend_from_slice(&[0x08, 0x00]);
        data.extend_from_slice(&[0x45, 0, 0, 28, 0, 0, 0, 0, 64, 17, 0, 0]);
        data.extend_from_slice(&[1, 1, 1, 1, 2, 2, 2, 2]);
        data.extend_from_slice(&source.to_be_bytes());
        data.extend_from_slice(&[0x13, 0x88, 0, 8, 0, 0]);
        Packet { data, timestamp_ms }
    };
    let run = RunHandle::default();
    let packets = vec![udp(23301, 1000), udp(443, 2000), udp(23301, 4500)];
    let mut stream = stream_of(Game::Hsr, packets, &run);

    assert!(matches!(stream.next(None), Received::Packet(_)));
    stream.count_rest();

    let report = Game::Hsr.capture_report(
        "test",
        false,
        &BTreeMap::new(),
        &stream.progress,
        &Err(ExportError::CaptureEnded),
    );
    for line in [
        "Packets: 3 over 3.5s",
        "Ethernet: 2 received, 0 sent",
        "Other ports: {443: 1}",
        "Packets read: 1 of 3",
    ] {
        assert!(report.lines().any(|l| l == line), "{line} in\n{report}");
    }
}

/// Answer one request with this status and body, and return where.
fn serve(status: &'static str, body: String) -> String {
    use std::io::{Read, Write};

    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/keys.json", listener.local_addr().unwrap());
    thread::spawn(move || {
        let (mut client, _) = listener.accept().unwrap();
        let _ = client.read(&mut [0; 4096]);
        let _ = write!(
            client,
            "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
    });
    url
}

fn key_file(keys: &[(&str, u8)]) -> String {
    let keys: serde_json::Map<_, _> = keys
        .iter()
        .map(|(name, byte)| {
            (
                name.to_string(),
                BASE64_STANDARD.encode([*byte; 4096]).into(),
            )
        })
        .collect();
    serde_json::Value::Object(keys).to_string()
}

#[test]
fn downloaded_keys_join_the_shipped_ones() {
    let shipped = Keys::shipped(Game::Hsr).unwrap().by_version::<u32>();
    let corrected = *shipped.keys().next().unwrap();

    let body = key_file(&[("1", 7), (&corrected.to_string(), 8), ("not a version", 9)]);
    let keys = Keys::shipped_and_from(Game::Hsr, &serve("200 OK", body))
        .unwrap()
        .by_version::<u32>();
    assert_eq!(keys.len(), shipped.len() + 1);
    assert_eq!(keys[&1], [7; 4096]);
    assert_eq!(keys[&corrected], [8; 4096]);
    for (version, key) in shipped.iter().filter(|(v, _)| **v != corrected) {
        assert_eq!(&keys[version], key);
    }

    // For ZZZ, the sniffer tries the last one first.
    let shipped = Keys::shipped(Game::Zzz).unwrap().in_order();
    let body = key_file(&[("prod-gf-jp", 7)]);
    let keys = Keys::shipped_and_from(Game::Zzz, &serve("200 OK", body))
        .unwrap()
        .in_order();
    assert_eq!(keys[..shipped.len()], shipped);
    assert_eq!(keys[shipped.len()..], [[7; 4096]]);
}

#[test]
fn the_shipped_keys_do_without_a_download() {
    let short = format!(r#"{{"1": "{}"}}"#, BASE64_STANDARD.encode([7; 16]));
    for url in [
        serve("200 OK", "<html>Not keys</html>".to_string()),
        serve("200 OK", short),
        serve("200 OK", r#"{"1": 5}"#.to_string()),
        serve("404 Not Found", key_file(&[("1", 7)])),
        "http://127.0.0.1:1/keys.json".to_string(),
    ] {
        let keys = Keys::shipped_and_from(Game::Hsr, &url).unwrap();
        assert_eq!(keys, Keys::shipped(Game::Hsr).unwrap(), "{url}");
    }
}

#[test]
#[ignore = "needs the internet"]
fn the_repository_has_the_shipped_keys() {
    for game in [Game::Hsr, Game::Gi, Game::Zzz] {
        let started = Instant::now();
        let latest = Keys::latest(game).unwrap();
        println!(
            "{}: {} keys in {:?}",
            game.name(),
            latest.in_order().len(),
            started.elapsed()
        );
        assert!(
            latest
                .in_order()
                .starts_with(&Keys::shipped(game).unwrap().in_order())
        );
    }
}

// The rest need real captures, which hold login data and don't belong in the
// repository. STARDB_CAPTURES is a directory with:
//   {name}.pcapng               the captures
//   {hsr,gi,zzz}-achievements.json   what stardb.gg serves for them
//   expected.txt                lines of "name game regular arcade" for ZZZ
//                               and "name game total" for the others
// Run with: cargo test --features pktmon -- --ignored --nocapture

fn captures_dir() -> PathBuf {
    PathBuf::from(std::env::var("STARDB_CAPTURES").expect("STARDB_CAPTURES is not set"))
}

fn game_named(name: &str) -> Game {
    match name {
        "hsr" => Game::Hsr,
        "gi" => Game::Gi,
        "zzz" => Game::Zzz,
        _ => panic!("unknown game {name}"),
    }
}

fn game_ids(game: &str) -> Vec<(u32, bool)> {
    #[derive(serde::Deserialize)]
    struct Achievement {
        id: u32,
        #[serde(default)]
        arcade: bool,
    }
    let path = captures_dir().join(format!("{game}-achievements.json"));
    let achievements: Vec<Achievement> =
        serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    achievements.into_iter().map(|a| (a.id, a.arcade)).collect()
}

fn game_data(game: &str) -> GameData {
    GameData {
        achievement_ids: game_ids(game),
        keys: Keys::shipped(game_named(game)).unwrap(),
    }
}

fn capture(name: &str) -> CaptureFile {
    let path = captures_dir().join(format!("{name}.pcapng"));
    read_capture(&std::fs::read(path).unwrap()).unwrap()
}

fn as_packets(packets: Vec<CapturedPacket>) -> Vec<Packet> {
    packets
        .into_iter()
        .map(|p| Packet {
            data: p.data,
            timestamp_ms: p.timestamp_ms,
        })
        .collect()
}

fn expected() -> Vec<Vec<String>> {
    std::fs::read_to_string(captures_dir().join("expected.txt"))
        .unwrap()
        .lines()
        .map(|line| line.split_whitespace().map(str::to_string).collect())
        .collect()
}

/// Stopping has to work while no packet ever arrives, which is exactly when a
/// capture blocks. Only needs a network device, and permission to use it.
#[test]
#[ignore = "opens a real capture"]
fn a_live_capture_stops_promptly_without_any_packets() {
    let (device_tx, device_rx) = mpsc::channel();
    let (message_tx, message_rx) = mpsc::channel();
    let run = RunHandle::default();

    let captures = Game::Hsr
        .start_captures(device_tx, &message_tx, &run)
        .unwrap();
    println!("{} capture(s) started", captures.len());
    thread::sleep(Duration::from_secs(2));

    let stopping = Instant::now();
    run.stop();
    for capture in captures {
        println!("capture ended with {:?}", capture.join().unwrap());
    }
    println!("stopped in {:?}", stopping.elapsed());
    assert!(stopping.elapsed() < Duration::from_secs(3));

    drop((device_rx, message_rx));
}

#[test]
#[ignore = "needs STARDB_CAPTURES"]
fn captures_give_the_expected_achievements() {
    let run = RunHandle::default();
    for line in expected() {
        let (name, game_name) = (&line[0], &line[1]);
        let game = game_named(game_name);
        let file = capture(name);
        let (truncated, unsupported) = (file.truncated, file.unsupported_links.clone());
        let (outcome, progress) = game.replay_packets(&game_data(game_name), file, &run);
        println!(
            "{}\n",
            game.capture_report(name, truncated, &unsupported, &progress, &outcome)
        );

        let achievements = outcome.unwrap();
        if game == Game::Zzz {
            assert_eq!(
                achievements.breakdown,
                Some(Breakdown {
                    regular: Some(line[2].parse().unwrap()),
                    arcade: Some(line[3].parse().unwrap()),
                }),
                "{name}"
            );
        } else {
            assert_eq!(
                achievements.ids.len(),
                line[2].parse::<usize>().unwrap(),
                "{name}"
            );
        }
    }
}

#[test]
#[ignore = "needs STARDB_CAPTURES"]
fn a_capture_without_its_login_says_so() {
    let run = RunHandle::default();
    for line in expected() {
        let (name, game_name) = (&line[0], &line[1]);
        let game = game_named(game_name);
        let mut file = capture(name);
        file.packets.drain(..file.packets.len() / 2);
        let (outcome, progress) = game.replay_packets(&game_data(game_name), file, &run);
        println!(
            "{name}: {:?}, handshakes {}",
            outcome.as_ref().err(),
            progress.handshakes
        );
        assert_eq!(progress.handshakes, 0, "{name}");
        assert!(
            matches!(
                outcome,
                Err(ExportError::CaptureEnded
                    | ExportError::KeyMissing {
                        saw_handshake: false,
                        ..
                    })
            ),
            "{name}: {:?}",
            outcome.as_ref().err()
        );
    }
}

#[test]
#[ignore = "needs STARDB_CAPTURES"]
fn a_capture_without_a_matching_key_says_so() {
    let run = RunHandle::default();
    for line in expected() {
        let (name, game_name) = (&line[0], &line[1]);
        let game = game_named(game_name);
        let ids = game_ids(game_name);
        let packets = as_packets(capture(name).packets);
        let mut stream = stream_of(game, packets, &run);
        let outcome = match game {
            Game::Zzz => zzz::sniff_with_keys(vec![vec![0; 16]], &ids, &mut stream),
            Game::Gi => gi::sniff_with_keys(Default::default(), &ids, &mut stream),
            Game::Hsr => hsr::sniff_with_keys(Default::default(), &ids, &mut stream),
        };
        println!(
            "{name}: {:?} after {} packets",
            outcome.as_ref().err(),
            stream.progress.packets
        );
        assert!(
            matches!(
                outcome,
                Err(ExportError::KeyMissing {
                    saw_handshake: true,
                    ..
                })
            ),
            "{name}: {:?}",
            outcome.as_ref().err()
        );
    }
}
