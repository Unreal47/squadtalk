mod relay;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::Duration;
use server::{ServerHandle, ServerOptions};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let bind_addr: SocketAddr = args
        .next()
        .unwrap_or_else(|| "0.0.0.0:9987".to_string())
        .parse()?;
    let data_dir = PathBuf::from(args.next().unwrap_or_else(|| ".".to_string()));

    let handle = ServerHandle::start(ServerOptions {
        bind_addr,
        data_dir,
        admin_token_override: None,
        print_stdout: true,
    })
    .await?;

    let _ = tokio::signal::ctrl_c().await;
    handle.stop();
    tokio::time::sleep(Duration::from_millis(150)).await;
    Ok(())
}