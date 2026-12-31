use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::fs;
#[cfg(windows)]
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
#[cfg(unix)]
use std::process::Command;
#[cfg(windows)]
use std::process::Command;

const REPO: &str = "Unreal47/squadtalk";
const EMBEDDED_UPDATE_PUBLIC_KEY: &str =
    "65c331a9dc1bfdc4fd2e4d10a021007a2fcec9e6c76f5846b1ed0690941aa61e";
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

#[cfg(windows)]
fn quote_windows_cmd_arg(input: &str) -> String {
    format!("\"{}\"", input.replace('"', "\\\""))
}

fn update_public_key() -> Result<String, String> {
    if let Ok(key) = std::env::var("SQUADTALK_UPDATE_PUBKEY") {
        if !key.trim().is_empty() {
            return Ok(key.trim().to_string());
        }
    }
    if !EMBEDDED_UPDATE_PUBLIC_KEY.trim().is_empty() {
        return Ok(EMBEDDED_UPDATE_PUBLIC_KEY.to_string());
    }
    let candidates = [
        std::env::current_exe()
            .ok()
            .and_then(|path| path.parent().map(|parent| parent.join("update_pubkey.txt"))),
        Some(std::path::PathBuf::from("update_pubkey.txt")),
    ];
    for candidate in candidates.into_iter().flatten() {
        if let Ok(key) = std::fs::read_to_string(candidate) {
            let key = key.trim();
            if !key.is_empty() {
                return Ok(key.to_string());
            }
        }
    }
    Err("signed update public key is not configured".to_string())
}

pub async fn latest_server_version() -> Result<String, String> {
    let client = reqwest::Client::builder()
        .user_agent("squadtalk-server-updater")
        .build()
        .map_err(|e| format!("http client error: {e}"))?;
    let api_url = format!("https://api.github.com/repos/{REPO}/releases/latest");
    let rel: GhRelease = client
        .get(&api_url)
        .send()
        .await
        .map_err(|e| format!("release request failed: {e}"))?
        .error_for_status()
        .map_err(|e| format!("release status error: {e}"))?
        .json()
        .await
        .map_err(|e| format!("release json error: {e}"))?;
    Ok(rel.tag_name.trim_start_matches('v').to_string())
}

pub async fn run_server_update(current_version: &str, check_only: bool) -> Result<bool, String> {
    let client = reqwest::Client::builder()
        .user_agent("squadtalk-server-updater")
        .build()
        .map_err(|e| format!("http client error: {e}"))?;

    let api_url = format!("https://api.github.com/repos/{REPO}/releases/latest");
    let rel: GhRelease = client
        .get(&api_url)
        .send()
        .await
        .map_err(|e| format!("release request failed: {e}"))?
        .error_for_status()
        .map_err(|e| format!("release status error: {e}"))?
        .json()
        .await
        .map_err(|e| format!("release json error: {e}"))?;

    let latest_clean = rel.tag_name.trim_start_matches('v');
    if latest_clean.is_empty() || latest_clean == current_version {
        println!("[update] up to date ({current_version})");
        return Ok(false);
    }

    println!(
        "[update] new version available: {} -> {}",
        current_version, rel.tag_name
    );
    if check_only {
        return Ok(true);
    }

    let bin_name = if cfg!(windows) {
        format!("squadtalk-server-{tag}-windows-x64.exe", tag = rel.tag_name)
    } else {
        format!("squadtalk-server-{tag}-linux-amd64", tag = rel.tag_name)
    };
    let sha_name = format!("{bin_name}.sha256");
    let sig_name = format!("{bin_name}.sig");
    let bin = rel
        .assets
        .iter()
        .find(|a| a.name == bin_name)
        .ok_or_else(|| format!("missing asset {bin_name}"))?;
    let sha = rel
        .assets
        .iter()
        .find(|a| a.name == sha_name)
        .ok_or_else(|| format!("missing asset {sha_name}"))?;
    let sig = rel
        .assets
        .iter()
        .find(|a| a.name == sig_name)
        .ok_or_else(|| format!("missing signed asset {sig_name}"))?;

    let bin_bytes = client
        .get(&bin.browser_download_url)
        .send()
        .await
        .map_err(|e| format!("binary download failed: {e}"))?
        .error_for_status()
        .map_err(|e| format!("binary status error: {e}"))?
        .bytes()
        .await
        .map_err(|e| format!("binary read error: {e}"))?;

    let sha_text = client
        .get(&sha.browser_download_url)
        .send()
        .await
        .map_err(|e| format!("sha256 download failed: {e}"))?
        .error_for_status()
        .map_err(|e| format!("sha256 status error: {e}"))?
        .text()
        .await
        .map_err(|e| format!("sha256 read error: {e}"))?;

    let expected = sha_text
        .split_whitespace()
        .next()
        .unwrap_or("")
        .to_lowercase();
    let mut hasher = Sha256::new();
    hasher.update(&bin_bytes);
    let actual = format!("{:x}", hasher.finalize());

    if expected.is_empty() || actual != expected {
        return Err(format!(
            "sha256 mismatch: expected={expected}, actual={actual}"
        ));
    }

    let sig_text = client
        .get(&sig.browser_download_url)
        .send()
        .await
        .map_err(|e| format!("signature download failed: {e}"))?
        .error_for_status()
        .map_err(|e| format!("signature status error: {e}"))?
        .text()
        .await
        .map_err(|e| format!("signature read error: {e}"))?;
    let public_key = update_public_key()?;
    let mut signed_payload = b"squadtalk-update-v1:".to_vec();
    signed_payload.extend_from_slice(actual.as_bytes());
    net::verify_ed25519_signature(&public_key, &signed_payload, sig_text.trim())
        .map_err(|_| "Ed25519 update signature verification failed".to_string())?;

    let exe_path: PathBuf =
        std::env::current_exe().map_err(|e| format!("current_exe error: {e}"))?;
    #[cfg(windows)]
    {
        let stage_dir = exe_path
            .parent()
            .unwrap_or_else(|| std::path::Path::new("."))
            .join("squadtalk-server-update");
        fs::create_dir_all(&stage_dir)
            .map_err(|e| format!("create update directory error: {e}"))?;
        let staged_exe = stage_dir.join("squadtalk-server.new.exe");
        let bat_path = stage_dir.join("apply-update.cmd");
        fs::write(&staged_exe, &bin_bytes)
            .map_err(|e| format!("write staged server error: {e}"))?;

        let args = std::env::args_os()
            .skip(1)
            .map(|arg| quote_windows_cmd_arg(&arg.to_string_lossy()))
            .collect::<Vec<_>>()
            .join(" ");
        let bat = format!(
            "@echo off\r\n\
             ping -n 3 127.0.0.1 >nul\r\n\
             move /Y \"{target}\" \"{target}.bak\" >nul\r\n\
             move /Y \"{staged}\" \"{target}\" >nul\r\n\
             if errorlevel 1 move /Y \"{target}.bak\" \"{target}\" >nul & exit /b 1\r\n\
             start \"\" \"{target}\" {args}\r\n\
             del /F /Q \"{target}.bak\" >nul 2>&1\r\n\
             del /F /Q \"%~f0\" >nul 2>&1\r\n",
            target = exe_path.display(),
            staged = staged_exe.display(),
            args = args,
        );
        fs::write(&bat_path, bat).map_err(|e| format!("write Windows updater error: {e}"))?;
        fs::write(
            &stage_dir.join("pending-update.txt"),
            rel.tag_name.as_bytes(),
        )
        .ok();
        println!("[update] staged {} -> {}", rel.tag_name, exe_path.display());
        return Ok(true);
    }

    #[cfg(unix)]
    {
        let parent = exe_path.parent().ok_or("missing parent dir")?;
        let new_path = parent.join("squadtalk-server.new");
        let bak_path = parent.join("squadtalk-server.bak");

        fs::write(&new_path, &bin_bytes).map_err(|e| format!("write new binary error: {e}"))?;
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&new_path, fs::Permissions::from_mode(0o755))
            .map_err(|e| format!("chmod error: {e}"))?;

        let _ = fs::remove_file(&bak_path);
        let _ = fs::rename(&exe_path, &bak_path);
        if let Err(e) = fs::rename(&new_path, &exe_path) {
            let _ = fs::rename(&bak_path, &exe_path);
            return Err(format!("replace binary error: {e}"))?;
        }

        println!(
            "[update] installed {} -> {}",
            rel.tag_name,
            exe_path.display()
        );
        Ok(true)
    }
}

#[cfg(unix)]
pub fn restart_server() -> Result<(), String> {
    let exe_path = std::env::current_exe().map_err(|e| e.to_string())?;
    let args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    Command::new(&exe_path)
        .args(args)
        .spawn()
        .map_err(|e| format!("failed to restart server: {e}"))?;
    std::thread::sleep(std::time::Duration::from_millis(500));
    std::process::exit(0);
}

#[cfg(not(unix))]
pub fn restart_server() -> Result<(), String> {
    let exe_path = std::env::current_exe().map_err(|e| e.to_string())?;
    let stage_dir = exe_path
        .parent()
        .unwrap_or_else(|| std::path::Path::new("."))
        .join("squadtalk-server-update");
    let bat_path = stage_dir.join("apply-update.cmd");
    if !bat_path.exists() {
        return Err("no staged Windows server update found".to_string());
    }

    const CREATE_NO_WINDOW: u32 = 0x08000000;
    Command::new("cmd.exe")
        .args(["/C", bat_path.to_string_lossy().as_ref()])
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(|e| format!("failed to start Windows updater: {e}"))?;
    std::thread::sleep(std::time::Duration::from_millis(500));
    std::process::exit(0);
}
