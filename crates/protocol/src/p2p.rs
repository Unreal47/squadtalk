use serde::{Deserialize, Serialize};

/// Minimalny rozmiar zaszyfrowanej ramki: 4 B sender_id + 8 B seq + 16 B tag Poly1305
pub const P2P_AUDIO_HEADER_LEN: usize = 12;
pub const P2P_AUDIO_MIN_LEN: usize = P2P_AUDIO_HEADER_LEN + 16;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct P2pInvite {
    pub host_addr: String,
    pub host_pub_hex: String,
    pub room_name: String,
    #[serde(default)]
    pub has_password: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct P2pPeerInfo {
    pub peer_id: u32,
    pub nick: String,
    pub addr: String,
    pub ed25519_pub_hex: String,
    pub x25519_pub_hex: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum P2pControlMsg {
    Hello {
        nick: String,
        ed25519_pub_hex: String,
        x25519_pub_hex: String,
        signature_hex: String,
        #[serde(default)]
        password: Option<String>,
    },
    Welcome {
        assigned_id: u32,
        host_nick: String,
        host_x25519_pub_hex: String,
        peers: Vec<P2pPeerInfo>,
    },
    PeerJoined {
        peer: P2pPeerInfo,
    },
    PeerLeft {
        peer_id: u32,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct P2pAudioFrame {
    pub sender_id: u32,
    pub seq: u64,
    pub ciphertext: Vec<u8>,
}

impl P2pAudioFrame {
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(P2P_AUDIO_HEADER_LEN + self.ciphertext.len());
        out.extend_from_slice(&self.sender_id.to_be_bytes());
        out.extend_from_slice(&self.seq.to_be_bytes());
        out.extend_from_slice(&self.ciphertext);
        out
    }

    pub fn decode(bytes: &[u8]) -> Option<Self> {
        if bytes.len() < P2P_AUDIO_MIN_LEN {
            return None;
        }
        let sender_id = u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
        let seq = u64::from_be_bytes([
            bytes[4], bytes[5], bytes[6], bytes[7],
            bytes[8], bytes[9], bytes[10], bytes[11],
        ]);
        Some(Self {
            sender_id,
            seq,
            ciphertext: bytes[P2P_AUDIO_HEADER_LEN..].to_vec(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn p2p_audio_frame_roundtrip() {
        let frame = P2pAudioFrame {
            sender_id: 42,
            seq: 9001,
            ciphertext: vec![0xAA; 32],
        };
        let raw = frame.encode();
        assert_eq!(raw.len(), P2P_AUDIO_HEADER_LEN + 32);
        let decoded = P2pAudioFrame::decode(&raw).expect("decode");
        assert_eq!(decoded, frame);
    }

    #[test]
    fn p2p_audio_frame_rejects_short_packet() {
        assert!(P2pAudioFrame::decode(&[0u8; 20]).is_none());
    }
}