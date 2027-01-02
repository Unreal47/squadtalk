use std::path::PathBuf;

use anyhow::Result;
use client_core::{run_voice_client, AudioSettings, ClientConfig};

#[tokio::main]
async fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let server_addr = args.next().unwrap_or_else(|| "127.0.0.1:9988".to_string());
    let nick = args.next().unwrap_or_else(|| "CLI-User".to_string());
    let pinned_fingerprint = args.next();

    run_voice_client(ClientConfig {
        server_password: None,
        initial_room_id: None,
        initial_room_name: None,
        initial_room_password: None,
        server_addr,
        nick,
        identity_path: PathBuf::from("cli_identity.key"),
        pinned_fingerprint,
        initial_muted: false,
        initial_deafened: false,
        audio: AudioSettings::default(),
    })
    .await
}
