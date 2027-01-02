//! Connects many bots to a SquadTalk server, lets some of them talk and reports
//! delivery, latency and server load.

use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};
use bytes::Bytes;
use protocol::{ClientControlMsg, PacketHeader, ServerControlMsg, ServerStats};

const USAGE: &str = "squadtalk-loadtest [--server 127.0.0.1:9988] [--clients 500] [--rooms 4]
    [--speakers 10] [--seconds 30] [--ramp-ms 20] [--token ADMIN_TOKEN]

Speakers are spread over the rooms (channels 1..=rooms). The server limits
connections per IP; for a test from one machine start it with
SQUADTALK_MAX_CONNS_PER_IP set. --token makes the first bot Owner (and keeps it
Owner) so it can read server CPU and memory.";

const PAYLOAD_BYTES: usize = 160;
const MAX_LATENCY_MS: usize = 5000;

struct Options {
    server: SocketAddr,
    clients: usize,
    rooms: u16,
    speakers: usize,
    seconds: u64,
    ramp: Duration,
    token: Option<String>,
}

struct Shared {
    started: Instant,
    talking: AtomicBool,
    stopping: AtomicBool,
    connected: AtomicU64,
    failed: AtomicU64,
    dropped: AtomicU64,
    sent: AtomicU64,
    received: AtomicU64,
    send_errors: AtomicU64,
    control_bytes: AtomicU64,
    latency_ms: Vec<AtomicU64>,
    server_stats: Mutex<Option<ServerStats>>,
    first_error: Mutex<Option<String>>,
}

fn options() -> Result<Options> {
    let mut options = Options {
        server: "127.0.0.1:9988".parse()?,
        clients: 500,
        rooms: 4,
        speakers: 10,
        seconds: 30,
        ramp: Duration::from_millis(20),
        token: None,
    };
    let mut args = std::env::args().skip(1);
    while let Some(name) = args.next() {
        if name == "--help" || name == "-h" {
            println!("{USAGE}");
            std::process::exit(0);
        }
        let value = args
            .next()
            .with_context(|| format!("{name} needs a value\n{USAGE}"))?;
        match name.as_str() {
            "--server" => options.server = value.parse()?,
            "--clients" => options.clients = value.parse()?,
            "--rooms" => options.rooms = value.parse()?,
            "--speakers" => options.speakers = value.parse()?,
            "--seconds" => options.seconds = value.parse()?,
            "--ramp-ms" => options.ramp = Duration::from_millis(value.parse()?),
            "--token" => options.token = Some(value),
            _ => bail!("unknown option {name}\n{USAGE}"),
        }
    }
    if options.clients == 0 || options.rooms == 0 {
        bail!("--clients and --rooms must be at least 1");
    }
    Ok(options)
}

async fn read_frame(recv: &mut quinn::RecvStream, buffer: &mut Vec<u8>) -> Result<()> {
    let mut length = [0u8; 4];
    recv.read_exact(&mut length).await?;
    let length = u32::from_be_bytes(length) as usize;
    if length > protocol::MAX_CONTROL_FRAME {
        bail!("control frame too large: {length}");
    }
    buffer.resize(length, 0);
    recv.read_exact(buffer).await?;
    Ok(())
}

async fn bot(
    index: usize,
    options: Arc<Options>,
    shared: Arc<Shared>,
    key_dir: std::path::PathBuf,
) {
    if let Err(error) = run_bot(index, &options, &shared, &key_dir).await {
        shared.failed.fetch_add(1, Ordering::Relaxed);
        let mut first = shared.first_error.lock().unwrap();
        first.get_or_insert_with(|| format!("bot {index}: {error:#}"));
    }
}

async fn run_bot(
    index: usize,
    options: &Options,
    shared: &Arc<Shared>,
    key_dir: &std::path::Path,
) -> Result<()> {
    let identity = net::ClientIdentity::load_or_create(&key_dir.join(format!("{index}.key")))?;
    let (endpoint, conn, _) = net::connect_quic(options.server, None).await?;
    let (mut send, mut recv) = conn.accept_bi().await?;
    let ServerControlMsg::AuthChallenge { challenge_hex } = net::recv_control(&mut recv).await?
    else {
        bail!("expected a challenge");
    };
    net::send_control(
        &mut send,
        &ClientControlMsg::Hello {
            nick: format!("bot{index}"),
            public_key_hex: identity.public_key_hex.clone(),
            signature_hex: identity.sign_challenge(&challenge_hex)?,
            muted: false,
            deafened: false,
            password: None,
            supports_delta: true,
            initial_room_id: None,
            initial_room_name: None,
            initial_room_password: None,
        },
    )
    .await?;
    match net::recv_control(&mut recv).await? {
        ServerControlMsg::Welcome { .. } => {}
        other => bail!("expected a welcome, got {other:?}"),
    }
    shared.connected.fetch_add(1, Ordering::Relaxed);

    let room = 1 + (index % options.rooms as usize) as u16;
    if room != 1 {
        net::send_control(
            &mut send,
            &ClientControlMsg::SwitchRoom {
                room_id: room,
                password: None,
                invite_code: None,
            },
        )
        .await?;
    }
    let observer = index == 0 && options.token.is_some();
    if let Some(token) = options.token.as_ref().filter(|_| observer) {
        net::send_control(
            &mut send,
            &ClientControlMsg::ClaimAdmin {
                token: token.clone(),
            },
        )
        .await?;
    }

    let control_shared = Arc::clone(shared);
    let control = tokio::spawn(async move {
        let mut frame = Vec::new();
        while read_frame(&mut recv, &mut frame).await.is_ok() {
            control_shared
                .control_bytes
                .fetch_add(frame.len() as u64, Ordering::Relaxed);
            if observer && frame.starts_with(br#"{"type":"serverStats""#) {
                if let Ok(ServerControlMsg::ServerStats { stats }) = serde_json::from_slice(&frame)
                {
                    *control_shared.server_stats.lock().unwrap() = Some(stats);
                }
            }
        }
    });

    let voice_conn = conn.clone();
    let voice_shared = Arc::clone(shared);
    let voice = tokio::spawn(async move {
        while let Ok(data) = voice_conn.read_datagram().await {
            let Ok((_, payload)) = protocol::decode(&data) else {
                continue;
            };
            let Some(sent) = payload.get(..8) else {
                continue;
            };
            let sent = u64::from_be_bytes(sent.try_into().unwrap());
            let now = voice_shared.started.elapsed().as_micros() as u64;
            let ms = (now.saturating_sub(sent) / 1000) as usize;
            voice_shared.latency_ms[ms.min(MAX_LATENCY_MS)].fetch_add(1, Ordering::Relaxed);
            voice_shared.received.fetch_add(1, Ordering::Relaxed);
        }
    });

    // The first `speakers` bots are spread evenly over the rooms.
    let speaker = index < options.speakers;
    let mut tick = tokio::time::interval(Duration::from_millis(if speaker { 20 } else { 2000 }));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut payload = [0u8; PAYLOAD_BYTES];
    let mut packet = [0u8; protocol::MAX_UDP_PACKET];
    let mut sequence = 0u32;
    let mut last_stats = Instant::now();
    loop {
        tokio::select! {
            _ = conn.closed() => {
                shared.dropped.fetch_add(1, Ordering::Relaxed);
                break;
            }
            _ = tick.tick() => {}
        }
        if shared.stopping.load(Ordering::Relaxed) {
            conn.close(0u32.into(), b"test finished");
            endpoint.wait_idle().await;
            break;
        }
        if observer && last_stats.elapsed() >= Duration::from_secs(2) {
            last_stats = Instant::now();
            net::send_control(&mut send, &ClientControlMsg::GetServerStats).await?;
        }
        if speaker && shared.talking.load(Ordering::Relaxed) {
            sequence += 1;
            payload[..8]
                .copy_from_slice(&(shared.started.elapsed().as_micros() as u64).to_be_bytes());
            let header = PacketHeader::voice(room, 0, sequence, sequence.wrapping_mul(960));
            let length = protocol::encode(&header, &payload, &mut packet)?;
            match conn.send_datagram(Bytes::copy_from_slice(&packet[..length])) {
                Ok(()) => shared.sent.fetch_add(1, Ordering::Relaxed),
                Err(_) => shared.send_errors.fetch_add(1, Ordering::Relaxed),
            };
        }
    }
    control.abort();
    voice.abort();
    Ok(())
}

fn percentile(histogram: &[AtomicU64], total: u64, share: f64) -> usize {
    let target = (total as f64 * share).ceil() as u64;
    let mut seen = 0;
    for (ms, count) in histogram.iter().enumerate() {
        seen += count.load(Ordering::Relaxed);
        if seen >= target {
            return ms;
        }
    }
    histogram.len() - 1
}

#[tokio::main]
async fn main() -> Result<()> {
    let options = Arc::new(options()?);
    let key_dir = std::env::temp_dir().join(format!(
        "squadtalk-loadtest-{}",
        net::hex_encode(&net::random_bytes::<8>()?)
    ));
    std::fs::create_dir(&key_dir)?;
    let shared = Arc::new(Shared {
        started: Instant::now(),
        talking: AtomicBool::new(false),
        stopping: AtomicBool::new(false),
        connected: AtomicU64::new(0),
        failed: AtomicU64::new(0),
        dropped: AtomicU64::new(0),
        sent: AtomicU64::new(0),
        received: AtomicU64::new(0),
        send_errors: AtomicU64::new(0),
        control_bytes: AtomicU64::new(0),
        latency_ms: (0..=MAX_LATENCY_MS).map(|_| AtomicU64::new(0)).collect(),
        server_stats: Mutex::new(None),
        first_error: Mutex::new(None),
    });
    let load = |counter: &AtomicU64| counter.load(Ordering::Relaxed);

    let mut bots = Vec::new();
    for index in 0..options.clients {
        bots.push(tokio::spawn(bot(
            index,
            Arc::clone(&options),
            Arc::clone(&shared),
            key_dir.clone(),
        )));
        tokio::time::sleep(options.ramp).await;
    }
    let deadline = Instant::now() + Duration::from_secs(60);
    while load(&shared.connected) + load(&shared.failed) < options.clients as u64
        && Instant::now() < deadline
    {
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    println!(
        "Connected {}/{} in {:.1}s ({} failed)",
        load(&shared.connected),
        options.clients,
        shared.started.elapsed().as_secs_f32(),
        load(&shared.failed),
    );
    // Let room switches and state updates settle before measuring voice.
    tokio::time::sleep(Duration::from_secs(3)).await;

    let control_before = load(&shared.control_bytes);
    shared.talking.store(true, Ordering::Relaxed);
    let mut peak_cpu = 0.0f32;
    let mut peak_memory = 0;
    for _ in 0..options.seconds {
        tokio::time::sleep(Duration::from_secs(1)).await;
        if let Some(stats) = shared.server_stats.lock().unwrap().as_ref() {
            peak_cpu = peak_cpu.max(stats.cpu_pct.unwrap_or(0.0));
            peak_memory = peak_memory.max(stats.memory_bytes);
        }
    }
    shared.talking.store(false, Ordering::Relaxed);
    tokio::time::sleep(Duration::from_secs(2)).await;

    // Each speaker packet should reach everyone else in its room.
    let room_size = |room: usize| {
        options.clients / options.rooms as usize
            + usize::from(room < options.clients % options.rooms as usize)
    };
    let speakers = options.speakers.min(options.clients);
    let listeners_per_packet = (0..speakers)
        .map(|index| room_size(index % options.rooms as usize) - 1)
        .sum::<usize>() as f64
        / speakers.max(1) as f64;
    let expected = (load(&shared.sent) as f64 * listeners_per_packet) as u64;
    let received = load(&shared.received);

    println!(
        "Still connected: {}",
        load(&shared.connected) - load(&shared.dropped)
    );
    println!(
        "Voice sent: {}, send errors: {}",
        load(&shared.sent),
        load(&shared.send_errors)
    );
    println!(
        "Voice delivered: {received}/{expected} ({:.2}%)",
        received as f64 * 100.0 / expected.max(1) as f64
    );
    if received > 0 {
        println!(
            "Latency ms: p50 {}, p95 {}, p99 {}",
            percentile(&shared.latency_ms, received, 0.50),
            percentile(&shared.latency_ms, received, 0.95),
            percentile(&shared.latency_ms, received, 0.99),
        );
    }
    println!(
        "Control data received: {:.1} MB while joining, {:.1} MB while talking",
        control_before as f64 / 1e6,
        (load(&shared.control_bytes) - control_before) as f64 / 1e6
    );
    if let Some(stats) = shared.server_stats.lock().unwrap().as_ref() {
        println!(
            "Server: peak CPU {peak_cpu:.1}%, peak memory {} MB, rate limited {}, send errors {}",
            peak_memory / 1_048_576,
            stats.voice_rate_limited,
            stats.voice_send_errors
        );
    }
    if let Some(error) = shared.first_error.lock().unwrap().as_ref() {
        println!("First error: {error}");
    }
    shared.stopping.store(true, Ordering::Relaxed);
    for bot in bots {
        // Bots still connecting after the deadline are cancelled.
        if tokio::time::timeout(Duration::from_secs(5), bot)
            .await
            .is_err()
        {
            break;
        }
    }
    std::fs::remove_dir_all(&key_dir)?;
    Ok(())
}
