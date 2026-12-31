# Changelog

All notable changes to SquadTalk are documented in this file.

If you found a bug, give me all informations in https://github.com/Unreal47/squadtalk/discussions/4

## [0.5.63] - 2026-12-31
- The voice activation slider and level meters now use a decibel scale, so speech spans the bar instead of its first few percent. Your saved threshold is unchanged.
- The microphone meter in Settings refreshes much faster and lets peaks fall gradually.

## [0.5.62] - 2026-12-31
- Fixed opening Settings reconnecting you to the server.
- Auto-reconnect now works when the connection actually drops.

## [0.5.61] - 2026-12-31
- Fixed the performance panel overstating memory use on Windows; it now matches Task Manager.
- Fixed ping and incoming voice loss always showing 0; voice loss is now counted per speaker.

## [0.5.6] - 2026-12-31
- **Up to 500 concurrent users:**
  - Clients now receive only what changed, which greatly reduces traffic on busy servers.
  - An existing `server_info.json` keeps its old `max_clients` value; set it to `500` to use the new limit.
  - Added the `SQUADTALK_MAX_CONNS_PER_IP` setting and the `squadtalk-loadtest` tool.
- **Performance panel:**
  - Added an optional panel (the **Performance** button in the top bar) with app CPU, memory, ping and traffic.
  - The Owner and Administrators also see server statistics. These require an updated server and client.
- **Interface:**
  - Server and client messages are now shown in the language selected in the app.
  - Translated the remaining Polish-only entries in the user menu.
  - Renamed "Deafen" to "Sound off" / "Sound on".
  - Added an explanation when an old server blocks updating from the app.
- **Removed:** message reactions, editing and deleting.
- **Updating from 0.5.3 or older:** if the app says only the server owner can manage updates, update the server manually once.

## [0.5.5] - 2026-12-31
- **Permission groups:**
  - Added configurable groups with per-group permissions and per-channel group access.
  - Users can only grant permissions they hold themselves.
  - Members of restricted channels are hidden from users without access.
- **Interface:**
  - Reorganized the admin panel into Users, Groups, Channels and Server tabs, with permissions grouped by category.
  - Fixed subchannel placement in the channel tree and show the actual role on user badges.
  - Cleaned up the settings window, added missing translations and improved light-theme controls.
  - Fixed the missing "pin to favorites" button in server details.
- Update both the server and the client to use permission groups.

## [0.5.3] - 2026-12-29
- Wait for voice sessions to disconnect before restarting the client for an update.
- Prevent simultaneous dedicated-server and P2P sessions, including while connecting or disconnecting.
- Show localized errors when a connection or update must wait for another session.

## [0.5.2] - 2026-12-29
- **Administration fixes:**
  - Fixed owner role detection and wait for server confirmation before applying protected actions.
  - Fixed opening channel editing and permissions and added a warning before removing a channel password.
- **Simplified channels and chat:**
  - Removed channel invitation codes; channel entry uses permissions and passwords. P2P codes are unchanged.
  - Removed reaction, edit and delete controls from the chat UI; older clients remain supported.
  - Changed the short deafened status label to “sound off”.

## [0.5.1] - 2026-12-29
- **Localization fix:**
  - Restored English as the default UI language.
  - Replaced newly introduced hardcoded Polish labels with English/Polish i18n entries.
  - Added translations for profiles, friends, blocked users, moderation, channel permissions and server update controls.

## [0.5.0] - 2026-12-29
- **Server administration:**
  - Added Owner, Administrator, Moderator and User roles.
  - Added granular channel permissions, subchannels and channel-specific settings.
  - Added moderation actions, timeout, warnings and role-based audit events.
- **Favorites and connections:**
  - Added startup connection for a selected favorite server.
  - Added per-server nickname, password and TLS pinning settings.
- **Channels and chat:**
  - Added channel editing, parent channels and limited/expiring invitations.
  - Added chat reactions, editing, deletion and history search.
- **Reliability:**
  - Added RTT/loss reporting and automatic reconnect with channel restoration.
- **Security and updates:**
  - Added re-confirmation for critical Owner actions.
  - Added Linux and Windows server update assets, SHA-256 verification and Ed25519 signatures.
  - Added local profiles, friends and blocked-user lists.

## [0.4.188] - 2026-12-29
- **Audio control wording:**
  - Replaced “Deafen / Undeafen” with clearer “Sound off / Sound on” labels in the top bar.

## [0.4.187] - 2026-12-29
- **Top-bar audio controls:**
  - Added visible action labels for muting/unmuting the microphone and deafening/undeafening incoming audio.
  - Added translated labels and tooltips, plus dynamic `aria-pressed` and `aria-label` states for accessibility.

## [0.4.186] - 2026-12-29
- **Language selection fix:**
  - Exported `getAvailableLangs()` in the i18n API so the Settings language dropdown can populate built-in languages.
  - Added external locale discovery through `list_external_locales`, including custom locale parsing and merging.
  - Updated `setLanguage()` to apply external dictionaries and synchronized native tray/window strings.

## [0.4.184] - 2026-12-29
- **Native, audio, and network internationalization (i18n):**
  - Added `native_strings` runtime localization (`set_native_strings` / `ns`) in `client-gui` to dynamically update tray menu items (`show`, `mute`, `deafen`, `quit`), tray tooltips, file dialog filters/titles, and the Settings window title.
  - Added `list_external_locales` Tauri command to load external `*.json` locale packs (up to 512 KB) from a `locales/` directory next to the executable.
  - Normalized default microphone notices in `client-core` to English (`"Microphone"`, `"Switched microphone: ..."`).
  - Translated `TransportError` variants and TLS/crypto/certificate error messages in `net` to English.
  - Updated UI localization files and scripts (`i18n.js`, `locales/en.json`, `locales/pl.json`, `app.js`, `index.html`, `settings.html`, `theme.js`).
- **Cross-platform compatibility:**
  - Gated Windows-specific updater code with `#[cfg(windows)]` in `crates/client-gui/src/updater.rs` so `cargo check --workspace` passes on Linux as well.

## [0.4.183] - 2026-12-28

### Changes
- Translate remaining hardcoded UI/context menu strings and Poke/error/update messages using SquadI18n (en/pl), deduplicate CHANGELOG.md, fix renderBottom typo, and harden release.ps1

## [0.4.182] - 2026-12-28

### Changes
- Fix persistent centered Poke modal (#st-poke-modal) with custom reply input and Enter-to-send; log incoming, outgoing, reply, and error Poke events in the Events tab

## [0.4.181] - 2026-12-28
- Fix persistent centered Poke modal (#st-poke-modal) with custom reply input and Enter-to-send support.
- Ensure outgoing, incoming, and reply Poke events (including errors) are logged in the Events tab (state.logs + 
renderBottom()).

## [0.4.18] - 2026-12-28

### Changes
- Release v0.4.18

## [0.4.17] - 2026-12-28

### Changes
- feat(ui): show non-blocking update banner before modal
- docs(changelog): clean up duplicate 0.4.15/0.4.16 entries

## [0.4.16] - 2026-12-28

### Added
- Right-click context menu option **Zaczep (Poke)** for other users on the channel.
- Incoming Poke toast notifications with SfxKind::Poke alert playback (squadtalk://poked).
- Tauri poke_user command registration and event emission wiring in client-gui.

## [0.4.15] - 2026-12-28

### Added
- Protocol, server, and client-core support for PokeUser / Poked messages and SfxKind::Poke.

### Fixed
- Auto-update modal visibility and relay domain handling.

## [0.4.13] - 2026-12-28

### Fixed
- P2P PTT/VAD gating, RX gain with 	anh limiter, and shared live audio settings.
