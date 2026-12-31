pub mod e2ee;
pub mod stats;
use std::net::SocketAddr;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use argon2::Argon2;
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use protocol::{ProtocolError, MAX_CONTROL_FRAME};
use quinn::crypto::rustls::{QuicClientConfig, QuicServerConfig};
use quinn::{
    ClientConfig, Connection, Endpoint, RecvStream, SendStream, ServerConfig, TransportConfig,
};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, ServerName, UnixTime};
use serde::de::DeserializeOwned;
use serde::Serialize;
use sha2::{Digest, Sha256};
use thiserror::Error;

pub const ALPN_VOICE: &[u8] = b"voiceapp/1";
const AUTH_DOMAIN_PREFIX: &[u8] = b"voiceapp-auth-v1:";
const BODY_READ_TIMEOUT: Duration = Duration::from_secs(15);

#[derive(Debug, Error)]
pub enum TransportError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("protocol error: {0}")]
    Protocol(#[from] ProtocolError),
    #[error("TLS/crypto error: {0}")]
    Tls(String),
    #[error("QUIC connect error: {0}")]
    Connect(#[from] quinn::ConnectError),
    #[error("QUIC connection error: {0}")]
    Connection(#[from] quinn::ConnectionError),
    #[error("stream write error: {0}")]
    Write(#[from] quinn::WriteError),
    #[error("stream read error: {0}")]
    Read(#[from] quinn::ReadError),
    #[error("frame header read error: {0}")]
    ReadExact(#[from] quinn::ReadExactError),
    #[error("stream closed before end of frame")]
    UnexpectedEof,
    #[error("frame read timed out (Slowloris)")]
    BodyTimeout,
    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("control frame exceeds the limit ({0} B)")]
    FrameTooLarge(usize),
    #[error("invalid SHA-256 fingerprint (expected 64 hex characters)")]
    InvalidFingerprint,
    #[error("invalid Ed25519 authentication data")]
    InvalidAuth,
}

impl From<rustls::Error> for TransportError {
    fn from(value: rustls::Error) -> Self {
        Self::Tls(value.to_string())
    }
}

#[allow(deprecated)]
pub fn random_bytes<const N: usize>() -> Result<[u8; N], TransportError> {
    let provider = rustls::crypto::ring::default_provider();
    let mut out = [0u8; N];
    provider
        .secure_random
        .fill(&mut out)
        .map_err(|_| TransportError::Tls("Failed to obtain random bytes".into()))?;
    Ok(out)
}

pub fn hex_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

pub fn hex_decode(input: &str) -> Result<Vec<u8>, TransportError> {
    let s = input.trim();
    if s.len() % 2 != 0 {
        return Err(TransportError::InvalidAuth);
    }
    let mut out = Vec::with_capacity(s.len() / 2);
    for i in (0..s.len()).step_by(2) {
        let byte = u8::from_str_radix(&s[i..i + 2], 16).map_err(|_| TransportError::InvalidAuth)?;
        out.push(byte);
    }
    Ok(out)
}

pub fn write_secret_file(path: &Path, data: &[u8]) -> Result<(), TransportError> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    std::fs::write(path, data)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

pub fn sha256_bytes(data: &[u8]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(data);
    hasher.finalize().into()
}

pub fn format_fingerprint(bytes: &[u8; 32]) -> String {
    let mut out = String::with_capacity(32 * 3 - 1);
    for (i, b) in bytes.iter().enumerate() {
        if i > 0 {
            out.push(':');
        }
        out.push_str(&format!("{b:02X}"));
    }
    out
}

pub fn parse_fingerprint(input: &str) -> Result<[u8; 32], TransportError> {
    let cleaned: String = input
        .chars()
        .filter(|c| !matches!(c, ':' | ' ' | '-' | '\t' | '\r' | '\n'))
        .collect();
    if cleaned.len() != 64 {
        return Err(TransportError::InvalidFingerprint);
    }
    let mut out = [0u8; 32];
    for i in 0..32 {
        out[i] = u8::from_str_radix(&cleaned[i * 2..i * 2 + 2], 16)
            .map_err(|_| TransportError::InvalidFingerprint)?;
    }
    Ok(out)
}

pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

/// Starszy hash SHA-256 (wyłącznie do wstecznej zgodności z istniejącym `channels.json`).
fn legacy_sha256_password(channel_id: u16, password: &str) -> String {
    let digest = sha256_bytes(format!("voiceapp_ch_v1:{channel_id}:{password}").as_bytes());
    hex_encode(&digest)
}

/// Bezpieczne hashowanie hasła kanału przez Argon2id z losową solą 128-bitową.
pub fn hash_channel_password(password: &str) -> Result<String, TransportError> {
    let salt = random_bytes::<16>()?;
    let mut out = [0u8; 32];
    Argon2::default()
        .hash_password_into(password.as_bytes(), &salt, &mut out)
        .map_err(|e| TransportError::Tls(format!("Argon2id error: {e}")))?;
    Ok(format!(
        "argon2id${}${}",
        hex_encode(&salt),
        hex_encode(&out)
    ))
}

pub fn verify_channel_password(channel_id: u16, password: &str, stored: &str) -> bool {
    if let Some(rest) = stored.strip_prefix("argon2id$") {
        let Some((salt_hex, hash_hex)) = rest.split_once('$') else {
            return false;
        };
        let Ok(salt) = hex_decode(salt_hex) else {
            return false;
        };
        let Ok(expected) = hex_decode(hash_hex) else {
            return false;
        };
        if salt.len() != 16 || expected.len() != 32 {
            return false;
        }
        let mut actual = [0u8; 32];
        if Argon2::default()
            .hash_password_into(password.as_bytes(), &salt, &mut actual)
            .is_err()
        {
            return false;
        }
        return constant_time_eq(&actual, &expected);
    }

    // Wsteczna zgodność dla starszych kanałów z v0.2
    let legacy = legacy_sha256_password(channel_id, password);
    constant_time_eq(legacy.as_bytes(), stored.as_bytes())
}

pub fn derive_identity_id(pub_key_bytes: &[u8; 32]) -> String {
    let digest = sha256_bytes(pub_key_bytes);
    hex_encode(&digest[..8])
}

pub struct ClientIdentity {
    signing_key: SigningKey,
    pub public_key_hex: String,
    pub identity_id: String,
}

impl ClientIdentity {
    pub fn load_or_create(path: &Path) -> Result<Self, TransportError> {
        let seed: [u8; 32] = if path.exists() {
            let raw = std::fs::read_to_string(path)?;
            let bytes = hex_decode(&raw)?;
            bytes
                .try_into()
                .map_err(|_| TransportError::Tls("Uszkodzony plik klucza identity.key".into()))?
        } else {
            let fresh = random_bytes::<32>()?;
            write_secret_file(path, hex_encode(&fresh).as_bytes())?;
            fresh
        };

        let signing_key = SigningKey::from_bytes(&seed);
        let pub_bytes = signing_key.verifying_key().to_bytes();
        Ok(Self {
            signing_key,
            public_key_hex: hex_encode(&pub_bytes),
            identity_id: derive_identity_id(&pub_bytes),
        })
    }

    pub fn sign_challenge(&self, challenge_hex: &str) -> Result<String, TransportError> {
        let challenge = hex_decode(challenge_hex)?;
        if challenge.len() != 32 {
            return Err(TransportError::InvalidAuth);
        }
        let mut msg = Vec::with_capacity(AUTH_DOMAIN_PREFIX.len() + challenge.len());
        msg.extend_from_slice(AUTH_DOMAIN_PREFIX);
        msg.extend_from_slice(&challenge);
        let sig = self.signing_key.sign(&msg);
        Ok(hex_encode(&sig.to_bytes()))
    }
}

pub fn verify_challenge_signature(
    public_key_hex: &str,
    challenge_bytes: &[u8; 32],
    signature_hex: &str,
) -> Result<String, TransportError> {
    let pub_vec = hex_decode(public_key_hex)?;
    let pub_bytes: [u8; 32] = pub_vec
        .try_into()
        .map_err(|_| TransportError::InvalidAuth)?;
    let sig_vec = hex_decode(signature_hex)?;
    let sig_bytes: [u8; 64] = sig_vec
        .try_into()
        .map_err(|_| TransportError::InvalidAuth)?;

    let vk = VerifyingKey::from_bytes(&pub_bytes).map_err(|_| TransportError::InvalidAuth)?;
    let sig = Signature::from_bytes(&sig_bytes);

    let mut msg = Vec::with_capacity(AUTH_DOMAIN_PREFIX.len() + challenge_bytes.len());
    msg.extend_from_slice(AUTH_DOMAIN_PREFIX);
    msg.extend_from_slice(challenge_bytes);

    vk.verify_strict(&msg, &sig)
        .map_err(|_| TransportError::InvalidAuth)?;
    Ok(derive_identity_id(&pub_bytes))
}

pub fn verify_ed25519_signature(
    public_key_hex: &str,
    message: &[u8],
    signature_hex: &str,
) -> Result<(), TransportError> {
    let pub_vec = hex_decode(public_key_hex)?;
    let pub_bytes: [u8; 32] = pub_vec
        .try_into()
        .map_err(|_| TransportError::InvalidAuth)?;
    let sig_vec = hex_decode(signature_hex)?;
    let sig_bytes: [u8; 64] = sig_vec
        .try_into()
        .map_err(|_| TransportError::InvalidAuth)?;
    let vk = VerifyingKey::from_bytes(&pub_bytes).map_err(|_| TransportError::InvalidAuth)?;
    let sig = Signature::from_bytes(&sig_bytes);
    vk.verify_strict(message, &sig)
        .map_err(|_| TransportError::InvalidAuth)
}

pub fn load_or_create_admin_token(path: &Path) -> Result<String, TransportError> {
    if path.exists() {
        let existing = std::fs::read_to_string(path)?.trim().to_string();
        if !existing.is_empty() {
            return Ok(existing);
        }
    }
    let raw = random_bytes::<24>()?;
    let token = hex_encode(&raw);
    write_secret_file(path, token.as_bytes())?;
    Ok(token)
}

fn default_transport() -> Arc<TransportConfig> {
    let mut cfg = TransportConfig::default();
    if let Ok(timeout) = Duration::from_secs(15).try_into() {
        cfg.max_idle_timeout(Some(timeout));
    }
    cfg.keep_alive_interval(Some(Duration::from_secs(4)));
    Arc::new(cfg)
}

pub fn load_or_create_server_cert(
    cert_path: &Path,
    key_path: &Path,
) -> Result<(Vec<CertificateDer<'static>>, PrivateKeyDer<'static>, String), TransportError> {
    if cert_path.exists() && key_path.exists() {
        let cert_bytes = std::fs::read(cert_path)?;
        let key_bytes = std::fs::read(key_path)?;
        let fp = format_fingerprint(&sha256_bytes(&cert_bytes));
        let cert = CertificateDer::from(cert_bytes);
        let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key_bytes));
        return Ok((vec![cert], key, fp));
    }

    let certified =
        rcgen::generate_simple_self_signed(vec!["localhost".to_string(), "127.0.0.1".to_string()])
            .map_err(|e| TransportError::Tls(format!("Failed to generate certificate: {e}")))?;

    let cert_bytes = certified.cert.der().to_vec();
    let key_bytes = certified.key_pair.serialize_der();

    let _ = std::fs::write(cert_path, &cert_bytes);
    let _ = write_secret_file(key_path, &key_bytes);

    let fp = format_fingerprint(&sha256_bytes(&cert_bytes));
    let cert = CertificateDer::from(cert_bytes);
    let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key_bytes));
    Ok((vec![cert], key, fp))
}

#[allow(deprecated)]
pub fn build_server_endpoint(
    addr: SocketAddr,
    cert_chain: Vec<CertificateDer<'static>>,
    key_der: PrivateKeyDer<'static>,
) -> Result<Endpoint, TransportError> {
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let mut crypto = rustls::ServerConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13])?
        .with_no_client_auth()
        .with_single_cert(cert_chain, key_der)?;
    crypto.alpn_protocols = vec![ALPN_VOICE.to_vec()];

    let quic_crypto =
        QuicServerConfig::try_from(crypto).map_err(|e| TransportError::Tls(e.to_string()))?;
    let mut server_config = ServerConfig::with_crypto(Arc::new(quic_crypto));
    server_config.transport_config(default_transport());
    // Twarde limity anty-DoS na warstwie QUIC
    server_config.max_incoming(128);
    server_config.incoming_buffer_size(64 * 1024);
    server_config.incoming_buffer_size_total(4 * 1024 * 1024);
    server_config.retry_token_lifetime(Duration::from_secs(15));

    Ok(Endpoint::server(server_config, addr)?)
}

#[derive(Debug)]
struct PinOrTofuVerifier {
    expected_sha256: Option<[u8; 32]>,
    last_seen_sha256: Arc<Mutex<Option<[u8; 32]>>>,
    provider: Arc<rustls::crypto::CryptoProvider>,
}

impl ServerCertVerifier for PinOrTofuVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        let actual = sha256_bytes(end_entity.as_ref());
        if let Some(expected) = self.expected_sha256 {
            if actual != expected {
                return Err(rustls::Error::General(
                    "TLS certificate fingerprint does not match the one pinned in Favorites."
                        .to_string(),
                ));
            }
        }
        if let Ok(mut guard) = self.last_seen_sha256.lock() {
            *guard = Some(actual);
        }
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &rustls::DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &rustls::DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        self.provider
            .signature_verification_algorithms
            .supported_schemes()
    }
}

#[allow(deprecated)]
pub async fn connect_quic(
    server_addr: SocketAddr,
    pinned_fingerprint: Option<[u8; 32]>,
) -> Result<(Endpoint, Connection, String), TransportError> {
    let seen = Arc::new(Mutex::new(None::<[u8; 32]>));
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let verifier = Arc::new(PinOrTofuVerifier {
        expected_sha256: pinned_fingerprint,
        last_seen_sha256: Arc::clone(&seen),
        provider: Arc::clone(&provider),
    });

    let mut crypto = rustls::ClientConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13])?
        .dangerous()
        .with_custom_certificate_verifier(verifier)
        .with_no_client_auth();
    crypto.alpn_protocols = vec![ALPN_VOICE.to_vec()];

    let quic_crypto =
        QuicClientConfig::try_from(crypto).map_err(|e| TransportError::Tls(e.to_string()))?;
    let mut client_cfg = ClientConfig::new(Arc::new(quic_crypto));
    client_cfg.transport_config(default_transport());

    let bind_addr: SocketAddr = if server_addr.is_ipv6() {
        "[::]:0".parse().unwrap()
    } else {
        "0.0.0.0:0".parse().unwrap()
    };

    let mut endpoint = Endpoint::client(bind_addr)?;
    endpoint.set_default_client_config(client_cfg);

    let conn = endpoint.connect(server_addr, "localhost")?.await?;
    let fp = seen
        .lock()
        .ok()
        .and_then(|g| *g)
        .map(|b| format_fingerprint(&b))
        .unwrap_or_default();

    Ok((endpoint, conn, fp))
}

pub async fn send_control<T: Serialize>(
    send: &mut SendStream,
    msg: &T,
) -> Result<(), TransportError> {
    let data = serde_json::to_vec(msg)?;
    if data.len() > MAX_CONTROL_FRAME {
        return Err(TransportError::FrameTooLarge(data.len()));
    }
    let len_bytes = (data.len() as u32).to_be_bytes();
    send.write_all(&len_bytes).await?;
    send.write_all(&data).await?;
    Ok(())
}

/// Bezpieczny odczyt ramki: przyrostowa alokacja (maks. 64 KB na start) + timeout 15 s na treść.
pub async fn recv_control<T: DeserializeOwned>(recv: &mut RecvStream) -> Result<T, TransportError> {
    let mut len_bytes = [0u8; 4];
    recv.read_exact(&mut len_bytes).await?;
    let len = u32::from_be_bytes(len_bytes) as usize;
    if len == 0 || len > MAX_CONTROL_FRAME {
        return Err(TransportError::FrameTooLarge(len));
    }

    let mut buf = Vec::with_capacity(len.min(64 * 1024));
    let mut chunk = [0u8; 16 * 1024];

    let read_body = async {
        while buf.len() < len {
            let remaining = len - buf.len();
            let to_read = remaining.min(chunk.len());
            match recv.read(&mut chunk[..to_read]).await? {
                Some(0) | None => return Err(TransportError::UnexpectedEof),
                Some(n) => buf.extend_from_slice(&chunk[..n]),
            }
        }
        Ok::<(), TransportError>(())
    };

    tokio::time::timeout(BODY_READ_TIMEOUT, read_body)
        .await
        .map_err(|_| TransportError::BodyTimeout)??;

    Ok(serde_json::from_slice(&buf)?)
}
