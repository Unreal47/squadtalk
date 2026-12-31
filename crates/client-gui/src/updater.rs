use serde::{Deserialize, Serialize};
#[cfg(windows)]
use sha2::{Digest, Sha256};
#[cfg(windows)]
use std::fs;
#[cfg(windows)]
use std::os::windows::process::CommandExt;
#[cfg(windows)]
use std::process::Command;

#[cfg(windows)]
const REPO: &str = "Unreal47/squadtalk";
#[cfg(windows)]
const EXE_ASSET: &str = "SquadTalk-windows-x64.exe";
#[cfg(windows)]
const SHA_ASSET: &str = "SquadTalk-windows-x64.exe.sha256";
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x08000000;

#[derive(Deserialize)]
#[allow(dead_code)]
struct GhRelease {
    tag_name: String,
    assets: Vec<GhAsset>,
}

#[derive(Deserialize)]
#[allow(dead_code)]
struct GhAsset {
    name: String,
    browser_download_url: String,
}

#[derive(Serialize)]
pub struct UpdateInfo {
    pub current_version: String,
    pub latest_tag: String,
    pub has_update: bool,
    pub download_url: Option<String>,
    pub sha256_url: Option<String>,
}

#[cfg(windows)]
async fn fetch_latest_release() -> Result<GhRelease, String> {
    let client = reqwest::Client::builder()
        .user_agent("squadtalk-client-updater")
        .build()
        .map_err(|e| format!("http client error: {e}"))?;

    let url = format!("https://api.github.com/repos/{REPO}/releases/latest");
    client
        .get(&url)
        .send()
        .await
        .map_err(|e| format!("release request failed: {e}"))?
        .error_for_status()
        .map_err(|e| format!("release status error: {e}"))?
        .json()
        .await
        .map_err(|e| format!("release json error: {e}"))
}

#[tauri::command]
pub async fn check_update() -> Result<UpdateInfo, String> {
    let current = env!("CARGO_PKG_VERSION").to_string();

    #[cfg(not(windows))]
    {
        return Ok(UpdateInfo {
            current_version: current.clone(),
            latest_tag: current,
            has_update: false,
            download_url: None,
            sha256_url: None,
        });
    }

    #[cfg(windows)]
    {
        let rel = fetch_latest_release().await?;
        let latest_clean = rel.tag_name.trim_start_matches('v');
        let has_update = !latest_clean.is_empty() && latest_clean != current;

        let exe_versioned = format!("SquadTalk-{}-windows-x64.exe", rel.tag_name);
        let exe_asset = rel
            .assets
            .iter()
            .find(|a| a.name == exe_versioned)
            .or_else(|| {
                rel.assets.iter().find(|a| {
                    a.name.starts_with("SquadTalk-")
                        && !a.name.starts_with("SquadTalk-setup-")
                        && a.name.ends_with("-windows-x64.exe")
                })
            })
            .or_else(|| rel.assets.iter().find(|a| a.name == EXE_ASSET));

        let download_url = exe_asset.map(|a| a.browser_download_url.clone());
        let sha256_url = exe_asset
            .and_then(|exe| {
                let expected_sha = format!("{}.sha256", exe.name);
                rel.assets.iter().find(|a| a.name == expected_sha)
            })
            .or_else(|| rel.assets.iter().find(|a| a.name == SHA_ASSET))
            .map(|a| a.browser_download_url.clone());

        Ok(UpdateInfo {
            current_version: current,
            latest_tag: rel.tag_name,
            has_update,
            download_url,
            sha256_url,
        })
    }
}

#[tauri::command]
pub async fn apply_update(
    app: tauri::AppHandle,
    state: tauri::State<'_, crate::AppState>,
) -> Result<String, String> {
    #[cfg(not(windows))]
    {
        let _ = (app, state);
        return Err("auto-update is only supported on Windows".into());
    }

    #[cfg(windows)]
    {
        let _update_guard = crate::begin_update(&state)?;
        let info = check_update().await?;
        if !info.has_update {
            return Ok("already up to date".into());
        }

        let bin_url = info.download_url.ok_or("missing exe asset url")?;
        let sha_url = info.sha256_url.ok_or("missing sha256 asset url")?;

        let client = reqwest::Client::builder()
            .user_agent("squadtalk-client-updater")
            .build()
            .map_err(|e| format!("http client error: {e}"))?;

        let bin_bytes = client
            .get(&bin_url)
            .send()
            .await
            .map_err(|e| format!("download failed: {e}"))?
            .error_for_status()
            .map_err(|e| format!("download status error: {e}"))?
            .bytes()
            .await
            .map_err(|e| format!("read bytes error: {e}"))?;

        let sha_text = client
            .get(&sha_url)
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

        let current_exe = std::env::current_exe().map_err(|e| format!("current_exe error: {e}"))?;
        let stage_dir = std::env::temp_dir().join("SquadTalk-update");
        fs::create_dir_all(&stage_dir).map_err(|e| format!("mkdir error: {e}"))?;

        let staged_exe = stage_dir.join("SquadTalk.new.exe");
        let bat_path = stage_dir.join("apply_update.cmd");
        fs::write(&staged_exe, &bin_bytes).map_err(|e| format!("write staged exe error: {e}"))?;

        let bat = format!(
            "@echo off\r\nping -n 3 127.0.0.1 >nul\r\ncopy /Y \"{staged}\" \"{target}\" >nul\r\nstart \"\" \"{target}\"\r\ndel \"%~f0\"\r\n",
            staged = staged_exe.display(),
            target = current_exe.display()
        );
        fs::write(&bat_path, bat).map_err(|e| format!("write bat error: {e}"))?;

        let completions = {
            let lifecycle = state
                .session_lifecycle
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            lifecycle
                .completions
                .iter()
                .chain(&lifecycle.p2p_completions)
                .cloned()
                .collect()
        };
        if let Some(session) = state
            .p2p_session
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
        {
            session.stop();
        }
        crate::disconnect_for_update(
            &state.session,
            completions,
            std::time::Duration::from_secs(15),
        )
        .await?;

        Command::new("cmd.exe")
            .args(["/C", bat_path.to_str().unwrap_or("")])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map_err(|e| format!("spawn updater error: {e}"))?;

        app.exit(0);
        Ok(format!("updating to {}", info.latest_tag))
    }
}
