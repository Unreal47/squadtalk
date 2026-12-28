$root = "C:\Users\mrgan\Desktop\voice-app"
$utf8 = New-Object System.Text.UTF8Encoding $false
$path = Join-Path $root "crates\client-gui\src\main.rs"
$text = ([IO.File]::ReadAllText($path, [Text.Encoding]::UTF8)) -replace "`r`n", "`n"
$changed = $false

function Replace-Once {
    param([string]$Label, [string]$Old, [string]$New)
    if ($script:text.Contains($New.Trim())) {
        Write-Host "[SKIP] $Label (juz istnieje)" -ForegroundColor DarkGray
    } elseif ($script:text.Contains($Old)) {
        $idx = $script:text.IndexOf($Old)
        $script:text = $script:text.Substring(0, $idx) + $New + $script:text.Substring($idx + $Old.Length)
        $script:changed = $true
        Write-Host "[OK]   $Label" -ForegroundColor Green
    } else {
        Write-Host "[WARN] nie znaleziono -> $Label" -ForegroundColor Yellow
    }
}

# 1. Mapowanie "poke" -> SfxKind::Poke
Replace-Once "SfxKind::Poke mapping" `
    '        "alert" => SfxKind::Alert,' `
    "        `"alert`" => SfxKind::Alert,`n        `"poke`" => SfxKind::Poke,"

# 2. Obsluga ClientEvent::Poked (z odtwarzaniem dzwieku SfxKind::Poke)
$oldEv = "                ClientEvent::StateUpdated { channels, users } => {"
$newEv = @"
                ClientEvent::Poked { from_user_id, from_nick, message } => {
                    let s = snap_ref.lock().unwrap_or_else(|e| e.into_inner());
                    if s.session_id == session_id {
                        let _ = app_handle.emit(
                            "squadtalk://poked",
                            serde_json::json!({
                                "from_user_id": from_user_id,
                                "from_nick": from_nick,
                                "message": message
                            }),
                        );
                    }
                    drop(s);
                    client_core::play_sfx(SfxKind::Poke);
                }
                ClientEvent::StateUpdated { channels, users } => {
"@ -replace "`r`n", "`n"
Replace-Once "ClientEvent::Poked handler" $oldEv $newEv

# 3. Komenda Tauri poke_user
$oldCmd = @"
#[tauri::command]
fn send_chat(
"@ -replace "`r`n", "`n"
$newCmd = @"
#[tauri::command]
fn poke_user(
    target_user_id: u32,
    message: String,
    state: State<'_, AppState>,
) -> Result<(), String> {
    send_cmd(
        &state,
        ClientCommand::PokeUser {
            target_user_id,
            message,
        },
    )
}

#[tauri::command]
fn send_chat(
"@ -replace "`r`n", "`n"
Replace-Once "Tauri command poke_user" $oldCmd $newCmd

# 4. Rejestracja poke_user w generate_handler!
Replace-Once "generate_handler! poke_user" `
    "            send_chat," `
    "            send_chat,`n            poke_user,"

if ($changed) {
    [IO.File]::WriteAllText($path, $text, $utf8)
}