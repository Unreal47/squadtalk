use std::collections::HashMap;
use std::net::{SocketAddr, UdpSocket};
use std::time::{Duration, Instant};

use protocol::relay::{decode_relay_msg, encode_relay_msg, normalize_code, RelayMsg};

const MAX_ROOMS: usize = 4096;
const MAX_PEERS_PER_ROOM: usize = 32;

struct RoomEntry {
    host: SocketAddr,
    room_name: String,
    has_password: bool,
    peers: Vec<SocketAddr>,
    last_seen: Instant,
}

pub fn run_relay_server(bind_addr: &str) -> Result<(), String> {
    let sock = UdpSocket::bind(bind_addr).map_err(|e| format!("relay bind {bind_addr}: {e}"))?;
    sock.set_read_timeout(Some(Duration::from_secs(5)))
        .map_err(|e| e.to_string())?;
    println!("[squadtalk-relay] listening UDP on {bind_addr}");

    let mut rooms: HashMap<String, RoomEntry> = HashMap::new();
    let mut buf = vec![0u8; 4096];
    let ttl = Duration::from_secs(900);

    loop {
        match sock.recv_from(&mut buf) {
            Ok((n, src)) => {
                let now = Instant::now();
                rooms.retain(|_, r| now.duration_since(r.last_seen) < ttl);

                let Some(msg) = decode_relay_msg(&buf[..n]) else {
                    continue;
                };
                match msg {
                    RelayMsg::Ping => {
                        let _ = sock.send_to(&encode_relay_msg(&RelayMsg::Pong), src);
                    }
                    RelayMsg::Register {
                        room_code,
                        room_name,
                        has_password,
                    } => {
                        let code = normalize_code(&room_code);
                        if code.is_empty() {
                            continue;
                        }
                        if let Some(existing) = rooms.get_mut(&code) {
                            if existing.host != src {
                                let _ = sock.send_to(
                                    &encode_relay_msg(&RelayMsg::Error(
                                        "Room code already in use".into(),
                                    )),
                                    src,
                                );
                                continue;
                            }
                            if !room_name.is_empty() {
                                existing.room_name = room_name;
                            }
                            existing.has_password = has_password;
                            existing.last_seen = now;
                        } else {
                            if rooms.len() >= MAX_ROOMS {
                                continue;
                            }
                            rooms.insert(
                                code.clone(),
                                RoomEntry {
                                    host: src,
                                    room_name: if room_name.is_empty() {
                                        "SquadTalk P2P".into()
                                    } else {
                                        room_name
                                    },
                                    has_password,
                                    peers: Vec::new(),
                                    last_seen: now,
                                },
                            );
                        }
                        let _ = sock.send_to(
                            &encode_relay_msg(&RelayMsg::Registered { room_code: code }),
                            src,
                        );
                    }
                    RelayMsg::Join { room_code } => {
                        let code = normalize_code(&room_code);
                        if let Some(entry) = rooms.get_mut(&code) {
                            entry.last_seen = now;
                            if src != entry.host && !entry.peers.contains(&src) {
                                if entry.peers.len() >= MAX_PEERS_PER_ROOM {
                                    continue;
                                }
                                entry.peers.push(src);
                            }
                            let to_host = encode_relay_msg(&RelayMsg::PeerCandidate {
                                room_code: code.clone(),
                                peer_addr: src,
                                room_name: entry.room_name.clone(),
                                has_password: entry.has_password,
                            });
                            let _ = sock.send_to(&to_host, entry.host);

                            let to_peer = encode_relay_msg(&RelayMsg::PeerCandidate {
                                room_code: code,
                                peer_addr: entry.host,
                                room_name: entry.room_name.clone(),
                                has_password: entry.has_password,
                            });
                            let _ = sock.send_to(&to_peer, src);
                        } else {
                            let _ = sock.send_to(
                                &encode_relay_msg(&RelayMsg::Error(
                                    "Room not found or expired".into(),
                                )),
                                src,
                            );
                        }
                    }
                    RelayMsg::Data { room_code, payload } => {
                        let code = normalize_code(&room_code);
                        if let Some(entry) = rooms.get_mut(&code) {
                            let is_member = src == entry.host || entry.peers.contains(&src);
                            if !is_member {
                                continue;
                            }
                            entry.last_seen = now;
                            let pkt = encode_relay_msg(&RelayMsg::Data {
                                room_code: code,
                                payload,
                            });
                            if src == entry.host {
                                for p in &entry.peers {
                                    let _ = sock.send_to(&pkt, p);
                                }
                            } else {
                                let _ = sock.send_to(&pkt, entry.host);
                                for p in &entry.peers {
                                    if *p != src {
                                        let _ = sock.send_to(&pkt, p);
                                    }
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
            Err(e)
                if e.kind() == std::io::ErrorKind::WouldBlock
                    || e.kind() == std::io::ErrorKind::TimedOut => {}
            Err(e) => return Err(e.to_string()),
        }
    }
}
