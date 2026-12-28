use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::fs;
use std::path::PathBuf;

const REPO: &str = "Unreal47/squadtalk";
const BIN_ASSET: &str = "squadtalk-server-linux-amd64";
const SHA_ASSET: &str = "squadtalk-server-linux-amd64.sha256";

#[derive(Deserialize)]
struct GhRelease {
    tag_name: String,
    assets: Vec<GhAsset>,
}

#[derive(Deserialize)]
struct GhAsset {
    name: String,
    browser_download_url: String,
}

pub async fn run_server_update(current_version: &str, check_only: bool) -> Result<bool, String> {
    let client = reqwest::Client::builder()
        .user_agent("squadtalk-server-updater")
        .build()
        .map_err(|e| format!("http client error: {e}"))?;

    let api_url = format!("https://api.github.com/repos/{REPO}/releases/latest");
    let rel: GhRelease = client
        .get(&api_url)
        .send().await.map_err(|e| format!("release request failed: {e}"))?
        .error_for_status().map_err(|e| format!("release status error: {e}"))?
        .json().await.map_err(|e| format!("release json error: {e}"))?;

    let latest_clean = rel.tag_name.trim_start_matches('v');
    if latest_clean.is_empty() || latest_clean == current_version {
        println!("[update] up to date ({current_version})");
        return Ok(false);
    }

    println!("[update] new version available: {} -> {}", current_version, rel.tag_name);
    if check_only {
        return Ok(true);
    }

    let bin = rel.assets.iter().find(|a| a.name == BIN_ASSET)
        .ok_or_else(|| format!("missing asset {BIN_ASSET}"))?;
    let sha = rel.assets.iter().find(|a| a.name == SHA_ASSET)
        .ok_or_else(|| format!("missing asset {SHA_ASSET}"))?;

    let bin_bytes = client.get(&bin.browser_download_url)
        .send().await.map_err(|e| format!("binary download failed: {e}"))?
        .error_for_status().map_err(|e| format!("binary status error: {e}"))?
        .bytes().await.map_err(|e| format!("binary read error: {e}"))?;

    let sha_text = client.get(&sha.browser_download_url)
        .send().await.map_err(|e| format!("sha256 download failed: {e}"))?
        .error_for_status().map_err(|e| format!("sha256 status error: {e}"))?
        .text().await.map_err(|e| format!("sha256 read error: {e}"))?;

    let expected = sha_text.split_whitespace().next().unwrap_or("").to_lowercase();
    let mut hasher = Sha256::new();
    hasher.update(&bin_bytes);
    let actual = format!("{:x}", hasher.finalize());

    if expected.is_empty() || actual != expected {
        return Err(format!("sha256 mismatch: expected={expected}, actual={actual}"));
    }

    let exe_path: PathBuf = std::env::current_exe()
        .map_err(|e| format!("current_exe error: {e}"))?;
    let parent = exe_path.parent().ok_or("missing parent dir")?;
    let new_path = parent.join("squadtalk-server.new");
    let bak_path = parent.join("squadtalk-server.bak");

    fs::write(&new_path, &bin_bytes).map_err(|e| format!("write new binary error: {e}"))?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&new_path, fs::Permissions::from_mode(0o755))
            .map_err(|e| format!("chmod error: {e}"))?;
    }

    let _ = fs::remove_file(&bak_path);
    let _ = fs::rename(&exe_path, &bak_path);
    if let Err(e) = fs::rename(&new_path, &exe_path) {
        let _ = fs::rename(&bak_path, &exe_path);
        return Err(format!("replace binary error: {e}"))?;
    }

    println!("[update] installed {} -> {}", rel.tag_name, exe_path.display());
    Ok(true)
}