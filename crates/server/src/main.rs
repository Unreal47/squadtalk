mod relay;
use server::{ServerHandle, ServerOptions};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::Duration;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let raw_args: Vec<String> = std::env::args().skip(1).collect();
    if raw_args.iter().any(|a| a == "--help" || a == "-h") {
        println!("Usage: squadtalk-server [BIND_ADDR] [DATA_DIR] | --relay [BIND_ADDR] | --check-update | --update");
        return Ok(());
    }
    if let Some(pos) = raw_args.iter().position(|a| a == "--relay") {
        let relay_addr = raw_args
            .get(pos + 1)
            .filter(|a| !a.starts_with('-'))
            .map(String::as_str)
            .unwrap_or("0.0.0.0:8799");
        let _ = relay_addr.parse::<SocketAddr>()?;
        return relay::run_relay_server(relay_addr).map_err(anyhow::Error::msg);
    }
    if std::env::args().any(|a| a == "--check-update") {
        let has = server::update::run_server_update(env!("CARGO_PKG_VERSION"), true)
            .await
            .map_err(anyhow::Error::msg)?;
        println!(
            "{}",
            if has {
                "UPDATE_AVAILABLE"
            } else {
                "UP_TO_DATE"
            }
        );
        return Ok(());
    }
    if std::env::args().any(|a| a == "--update") {
        server::update::run_server_update(env!("CARGO_PKG_VERSION"), false)
            .await
            .map_err(anyhow::Error::msg)?;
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
