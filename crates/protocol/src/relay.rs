use std::net::SocketAddr;

pub const RELAY_MAGIC: &[u8; 4] = b"STR1";
pub const MAX_RELAY_PAYLOAD: usize = 1600;
pub const MAX_ROOM_CODE_LEN: usize = 16;
pub const MAX_ROOM_NAME_LEN: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RelayMsg {
    Register {
        room_code: String,
        room_name: String,
        has_password: bool,
    },
    Registered {
        room_code: String,
    },
    Join {
        room_code: String,
    },
    PeerCandidate {
        room_code: String,
        peer_addr: SocketAddr,
        room_name: String,
        has_password: bool,
    },
    Data {
        room_code: String,
        payload: Vec<u8>,
    },
    Ping,
    Pong,
    Error(String),
}

pub fn normalize_code(raw: &str) -> String {
    let clean: String = raw
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_uppercase())
        .take(8)
        .collect();
    if clean.len() == 8 {
        format!("{}-{}", &clean[..4], &clean[4..])
    } else {
        String::new()
    }
}

pub fn encode_relay_msg(msg: &RelayMsg) -> Vec<u8> {
    let mut out = Vec::with_capacity(128);
    out.extend_from_slice(RELAY_MAGIC);
    match msg {
        RelayMsg::Register {
            room_code,
            room_name,
            has_password,
        } => {
            out.push(1);
            write_str_bounded(&mut out, room_code, MAX_ROOM_CODE_LEN);
            write_str_bounded(&mut out, room_name, MAX_ROOM_NAME_LEN);
            out.push(u8::from(*has_password));
        }
        RelayMsg::Registered { room_code } => {
            out.push(2);
            write_str_bounded(&mut out, room_code, MAX_ROOM_CODE_LEN);
        }
        RelayMsg::Join { room_code } => {
            out.push(3);
            write_str_bounded(&mut out, room_code, MAX_ROOM_CODE_LEN);
        }
        RelayMsg::PeerCandidate {
            room_code,
            peer_addr,
            room_name,
            has_password,
        } => {
            out.push(4);
            write_str_bounded(&mut out, room_code, MAX_ROOM_CODE_LEN);
            write_str_bounded(&mut out, &peer_addr.to_string(), 64);
            write_str_bounded(&mut out, room_name, MAX_ROOM_NAME_LEN);
            out.push(u8::from(*has_password));
        }
        RelayMsg::Data { room_code, payload } => {
            out.push(5);
            write_str_bounded(&mut out, room_code, MAX_ROOM_CODE_LEN);
            let len = payload.len().min(MAX_RELAY_PAYLOAD) as u16;
            out.extend_from_slice(&len.to_be_bytes());
            out.extend_from_slice(&payload[..len as usize]);
        }
        RelayMsg::Ping => out.push(6),
        RelayMsg::Pong => out.push(7),
        RelayMsg::Error(e) => {
            out.push(8);
            write_str_bounded(&mut out, e, 120);
        }
    }
    out
}

pub fn decode_relay_msg(buf: &[u8]) -> Option<RelayMsg> {
    if buf.len() < 5 || buf.len() > 2048 || &buf[..4] != RELAY_MAGIC {
        return None;
    }
    let kind = buf[4];
    let mut pos = 5usize;
    match kind {
        1 => {
            let room_code = read_str_bounded(buf, &mut pos, MAX_ROOM_CODE_LEN)?;
            let room_name = read_str_bounded(buf, &mut pos, MAX_ROOM_NAME_LEN)?;
            let has_password = *buf.get(pos)? != 0;
            Some(RelayMsg::Register {
                room_code,
                room_name,
                has_password,
            })
        }
        2 => Some(RelayMsg::Registered {
            room_code: read_str_bounded(buf, &mut pos, MAX_ROOM_CODE_LEN)?,
        }),
        3 => Some(RelayMsg::Join {
            room_code: read_str_bounded(buf, &mut pos, MAX_ROOM_CODE_LEN)?,
        }),
        4 => {
            let room_code = read_str_bounded(buf, &mut pos, MAX_ROOM_CODE_LEN)?;
            let addr_s = read_str_bounded(buf, &mut pos, 64)?;
            let peer_addr: SocketAddr = addr_s.parse().ok()?;
            let room_name = read_str_bounded(buf, &mut pos, MAX_ROOM_NAME_LEN)?;
            let has_password = *buf.get(pos)? != 0;
            Some(RelayMsg::PeerCandidate {
                room_code,
                peer_addr,
                room_name,
                has_password,
            })
        }
        5 => {
            let room_code = read_str_bounded(buf, &mut pos, MAX_ROOM_CODE_LEN)?;
            let len = u16::from_be_bytes([*buf.get(pos)?, *buf.get(pos + 1)?]) as usize;
            pos += 2;
            if len == 0 || len > MAX_RELAY_PAYLOAD {
                return None;
            }
            let payload = buf.get(pos..pos + len)?.to_vec();
            Some(RelayMsg::Data { room_code, payload })
        }
        6 => Some(RelayMsg::Ping),
        7 => Some(RelayMsg::Pong),
        8 => Some(RelayMsg::Error(read_str_bounded(buf, &mut pos, 120)?)),
        _ => None,
    }
}

fn write_str_bounded(out: &mut Vec<u8>, s: &str, max_len: usize) {
    let b = s.as_bytes();
    let len = b.len().min(max_len).min(u8::MAX as usize) as u8;
    out.push(len);
    out.extend_from_slice(&b[..len as usize]);
}

fn read_str_bounded(buf: &[u8], pos: &mut usize, max_len: usize) -> Option<String> {
    let len = *buf.get(*pos)? as usize;
    *pos += 1;
    if len > max_len {
        return None;
    }
    let slice = buf.get(*pos..*pos + len)?;
    *pos += len;
    String::from_utf8(slice.to_vec()).ok()
}
