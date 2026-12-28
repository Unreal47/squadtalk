mod update;
mod relay;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::Duration;
use server::{ServerHandle, ServerOptions};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
        if std::env::args().any(|a| a == "--help" || a == "-h") {
        println!("Usage: squadtalk-server [BIND_ADDR] | --check-update | --update");
        return Ok(());
    }
if std::env::args().any(|a| a == "--check-update") {
        let has = update::run_server_update(env!("CARGO_PKG_VERSION"), true).await.map_err(anyhow::Error::msg)?;
        println!("{}", if has { "UPDATE_AVAILABLE" } else { "UP_TO_DATE" });
        return Ok(());
    }
    if std::env::args().any(|a| a == "--update") {
        update::run_server_update(env!("CARGO_PKG_VERSION"), false).await.map_err(anyhow::Error::msg)?;
        return Ok(());
    }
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