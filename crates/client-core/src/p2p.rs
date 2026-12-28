use std::collections::HashMap;
use std::io;
use std::net::SocketAddr;

use net::e2ee::E2eeSession;
use protocol::p2p::P2pAudioFrame;
use tokio::net::UdpSocket;

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use net::e2ee::E2eeKeypair;
use protocol::p2p::{P2pControlMsg, P2pInvite};
use std::time::Duration;

const CTRL_MAGIC: &[u8; 4] = b"STPC";
const INVITE_PREFIX: &str = "ST-P2P-";

fn hex_encode_32(bytes: &[u8; 32]) -> String {
    bytes.iter().map(|b| format!("{:02x}", b)).collect()
}

fn hex_decode_32(hex: &str) -> Option<[u8; 32]> {
    if hex.len() != 64 { return None; }
    let mut out = [0u8; 32];
    for i in 0..32 {
        out[i] = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(out)
}

pub fn encode_invite_code(invite: &P2pInvite) -> Result<String, serde_json::Error> {
    let json = serde_json::to_vec(invite)?;
    Ok(format!("{}{}", INVITE_PREFIX, URL_SAFE_NO_PAD.encode(json)))
}

pub fn decode_invite_code(code: &str) -> Option<P2pInvite> {
    let body = code.trim().strip_prefix(INVITE_PREFIX)?;
    let raw = URL_SAFE_NO_PAD.decode(body).ok()?;
    serde_json::from_slice(&raw).ok()
}

const MAX_UDP_PACKET: usize = 2048;

struct P2pPeerState {
    nick: String,
    addr: SocketAddr,
    session: E2eeSession,
}

pub struct P2pMesh {
    socket: UdpSocket,
    local_id: u32,
    tx_seq: u64,
    peers: HashMap<u32, P2pPeerState>,
    rx_buf: [u8; MAX_UDP_PACKET],
}

impl P2pMesh {
    pub async fn bind(bind_addr: SocketAddr, local_id: u32) -> io::Result<Self> {
        let socket = UdpSocket::bind(bind_addr).await?;
        Ok(Self {
            socket,
            local_id,
            tx_seq: 0,
            peers: HashMap::new(),
            rx_buf: [0u8; MAX_UDP_PACKET],
        })
    }

    pub fn local_addr(&self) -> io::Result<SocketAddr> {
        self.socket.local_addr()
    }

    pub fn add_peer(&mut self, peer_id: u32, nick: String, addr: SocketAddr, session: E2eeSession) -> String {
        let sas = session.safety_code().to_string();
        self.peers.insert(peer_id, P2pPeerState { nick, addr, session });
        sas
    }

    pub fn remove_peer(&mut self, peer_id: u32) {
        self.peers.remove(&peer_id);
    }

    pub fn peer_safety_codes(&self) -> Vec<(u32, String, String)> {
        self.peers
            .iter()
            .map(|(&id, p)| (id, p.nick.clone(), p.session.safety_code().to_string()))
            .collect()
    }

    pub async fn send_audio_frame(&mut self, opus_frame: &[u8]) -> usize {
        self.tx_seq = self.tx_seq.wrapping_add(1);
        let seq = self.tx_seq;
        let mut sent = 0usize;

        for peer in self.peers.values() {
            if let Ok(ciphertext) = peer.session.encrypt_frame(self.local_id, seq, opus_frame) {
                let packet = P2pAudioFrame {
                    sender_id: self.local_id,
                    seq,
                    ciphertext,
                }
                .encode();
                if self.socket.send_to(&packet, peer.addr).await.is_ok() {
                    sent += 1;
                }
            }
        }
        sent
    }

    pub async fn recv_audio_frame(&mut self) -> io::Result<Option<(u32, Vec<u8>)>> {
        let (len, _from) = self.socket.recv_from(&mut self.rx_buf).await?;
        let Some(frame) = P2pAudioFrame::decode(&self.rx_buf[..len]) else {
            return Ok(None);
        };
        let Some(peer) = self.peers.get(&frame.sender_id) else {
            return Ok(None);
        };
        match peer.session.decrypt_frame(frame.sender_id, frame.seq, &frame.ciphertext) {
            Ok(plaintext) => Ok(Some((frame.sender_id, plaintext))),
            Err(()) => Ok(None),
        }
    }
    pub async fn accept_one_peer(
        &mut self,
        host_nick: &str,
        expected_password: Option<&str>,
        next_peer_id: u32,
        timeout: Duration,
    ) -> io::Result<Option<(u32, String, String)>> {
        let recv_res = tokio::time::timeout(timeout, self.socket.recv_from(&mut self.rx_buf)).await;
        let Ok(Ok((len, peer_addr))) = recv_res else { return Ok(None); };
        if len < 4 || &self.rx_buf[..4] != CTRL_MAGIC { return Ok(None); }
        let Ok(P2pControlMsg::Hello { nick, x25519_pub_hex, password, .. }) =
            serde_json::from_slice::<P2pControlMsg>(&self.rx_buf[4..len]) else { return Ok(None); };

        if let Some(exp) = expected_password.filter(|p| !p.is_empty()) {
            let got = password.as_deref().unwrap_or("");
            if !net::constant_time_eq(got.as_bytes(), exp.as_bytes()) {
                return Ok(None);
            }
        }
        let Some(peer_pub) = hex_decode_32(&x25519_pub_hex) else { return Ok(None); };
        let host_kp = E2eeKeypair::generate();
        let host_pub_hex = hex_encode_32(&host_kp.public_bytes());
        let sas = self.add_peer(next_peer_id, nick.clone(), peer_addr, host_kp.into_session(peer_pub));

        let welcome = P2pControlMsg::Welcome {
            assigned_id: next_peer_id,
            host_nick: host_nick.to_string(),
            host_x25519_pub_hex: host_pub_hex,
            peers: Vec::new(),
        };
        let mut pkt = CTRL_MAGIC.to_vec();
        pkt.extend_from_slice(&serde_json::to_vec(&welcome).unwrap_or_default());
        self.socket.send_to(&pkt, peer_addr).await?;
        Ok(Some((next_peer_id, nick, sas)))
    }

    pub async fn join_host(
        bind_addr: SocketAddr,
        invite: &P2pInvite,
        nick: &str,
        ed25519_pub_hex: &str,
        password: Option<String>,
        timeout: Duration,
    ) -> io::Result<Option<(Self, String, String)>> {
        let host_addr: SocketAddr = invite.host_addr.parse().map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "bad host addr"))?;
        let mut mesh = Self::bind(bind_addr, 0).await?;
        let kp = E2eeKeypair::generate();
        let hello = P2pControlMsg::Hello {
            nick: nick.to_string(),
            ed25519_pub_hex: ed25519_pub_hex.to_string(),
            x25519_pub_hex: hex_encode_32(&kp.public_bytes()),
            signature_hex: String::new(),
            password,
        };
        let mut pkt = CTRL_MAGIC.to_vec();
        pkt.extend_from_slice(&serde_json::to_vec(&hello).unwrap_or_default());
        mesh.socket.send_to(&pkt, host_addr).await?;

        let recv_res = tokio::time::timeout(timeout, mesh.socket.recv_from(&mut mesh.rx_buf)).await;
        let Ok(Ok((len, _))) = recv_res else { return Ok(None); };
        if len < 4 || &mesh.rx_buf[..4] != CTRL_MAGIC { return Ok(None); }
        let Ok(P2pControlMsg::Welcome { assigned_id, host_nick, host_x25519_pub_hex, .. }) =
            serde_json::from_slice::<P2pControlMsg>(&mesh.rx_buf[4..len]) else { return Ok(None); };
        let Some(host_pub) = hex_decode_32(&host_x25519_pub_hex) else { return Ok(None); };

        mesh.local_id = assigned_id;
        let sas = mesh.add_peer(1, host_nick.clone(), host_addr, kp.into_session(host_pub));
        Ok(Some((mesh, host_nick, sas)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use net::e2ee::E2eeKeypair;

    #[tokio::test]
    async fn p2p_mesh_two_peers_e2ee_audio_roundtrip() {
        let mut alice = P2pMesh::bind("127.0.0.1:0".parse().unwrap(), 1).await.unwrap();
        let mut bob = P2pMesh::bind("127.0.0.1:0".parse().unwrap(), 2).await.unwrap();
        let a_addr = alice.local_addr().unwrap();
        let b_addr = bob.local_addr().unwrap();

        let a_kp = E2eeKeypair::generate();
        let b_kp = E2eeKeypair::generate();
        let (a_pub, b_pub) = (a_kp.public_bytes(), b_kp.public_bytes());

        let sas_a = alice.add_peer(2, "Bob".into(), b_addr, a_kp.into_session(b_pub));
        let sas_b = bob.add_peer(1, "Alice".into(), a_addr, b_kp.into_session(a_pub));
        assert_eq!(sas_a, sas_b);

        let sent = alice.send_audio_frame(b"opus-frame-from-alice").await;
        assert_eq!(sent, 1);
        let (sender, pt) = bob.recv_audio_frame().await.unwrap().expect("bob recv");
        assert_eq!(sender, 1);
        assert_eq!(pt, b"opus-frame-from-alice");

        let sent_back = bob.send_audio_frame(b"opus-frame-from-bob").await;
        assert_eq!(sent_back, 1);
        let (sender2, pt2) = alice.recv_audio_frame().await.unwrap().expect("alice recv");
        assert_eq!(sender2, 2);
        assert_eq!(pt2, b"opus-frame-from-bob");
    }

    #[tokio::test]
    async fn p2p_mesh_drops_corrupted_or_unknown_packet() {
        let mut bob = P2pMesh::bind("127.0.0.1:0".parse().unwrap(), 2).await.unwrap();
        let b_addr = bob.local_addr().unwrap();
        let attacker = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        attacker.send_to(&[0xDE, 0xAD, 0xBE, 0xEF], b_addr).await.unwrap();
        assert!(bob.recv_audio_frame().await.unwrap().is_none());
    }
    #[tokio::test]
    async fn p2p_invite_and_handshake_e2ee_roundtrip() {
        let mut host = P2pMesh::bind("127.0.0.1:0".parse().unwrap(), 1).await.unwrap();
        let invite = P2pInvite {
            host_addr: host.local_addr().unwrap().to_string(),
            host_pub_hex: "host_ed25519".into(),
            room_name: "Squad".into(),
            has_password: true,
        };
        let code = encode_invite_code(&invite).unwrap();
        let decoded = decode_invite_code(&code).expect("decode invite");
        assert_eq!(decoded, invite);

        let host_task = tokio::spawn(async move {
            let res = host.accept_one_peer("Host", Some("secret123"), 2, Duration::from_secs(2)).await.unwrap();
            (host, res)
        });

        let (mut guest, host_nick, guest_sas) = P2pMesh::join_host(
            "127.0.0.1:0".parse().unwrap(),
            &decoded,
            "Guest",
            "guest_ed25519",
            Some("secret123".into()),
            Duration::from_secs(2),
        ).await.unwrap().expect("guest joined");

        let (mut host, host_res) = host_task.await.unwrap();
        let (peer_id, peer_nick, host_sas) = host_res.expect("host accepted");
        assert_eq!(peer_id, 2);
        assert_eq!(peer_nick, "Guest");
        assert_eq!(host_nick, "Host");
        assert_eq!(host_sas, guest_sas);

        guest.send_audio_frame(b"hello-p2p-e2ee").await;
        let (sender, pt) = host.recv_audio_frame().await.unwrap().expect("host recv");
        assert_eq!(sender, 2);
        assert_eq!(pt, b"hello-p2p-e2ee");
    }
}