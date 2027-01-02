# Changelog

All notable changes to SquadTalk are documented in this file.

If you found a bug, give me all informations in https://github.com/Unreal47/squadtalk/discussions/4

## [0.5.75] - 2027-01-02

### Changes
- Added a native Rust screen-streaming pipeline for Windows using Windows Graphics Capture, D3D11 GPU color conversion, Media Foundation H.264 encoding (60 FPS Full HD without WebView2 background throttling), and hardware-accelerated WebCodecs `VideoDecoder` playback.
- Added native display and application window selection inside the screen-share modal with automatic audio PID matching and automatic stream shutdown when a shared window closes.
- Added keyframe-preserving `VecDeque` video mailboxes and `RequestScreenKeyframe` / `ScreenKeyframeRequested` recovery across protocol, server, and client.
- Fixed deafened (`deafened`) clients muting watched screen-share audio: voice chat mute/deafen no longer blocks `PacketType::ScreenAudio`.
- Removed the chat search input, log clear button, and `(opt.)` / `(opcj.)` suffix from password fields.

## [0.5.74] - 2027-01-02

### Changes
- Rebuilt screen-sharing video transport over dedicated binary QUIC streams with latest-frame-only replacement, off-main-thread JPEG encoding/decoding, and adaptive bandwidth/quality control (eliminating preview lag and control-stream blocking).
- Added Windows WASAPI Process Loopback capture so screen sharing can capture a single application/game or system audio excluding SquadTalk itself (preventing microphone bleed and self-echo), encoded in Opus (`Application::Audio`).
- Added a `LIVE` indicator badge next to sharing users in the channel tree, plus Watch / Stop watching controls and stream volume slider.
- Fixed preview window closing and fullscreen toggling so dismissed previews stay closed and stream audio stops immediately.
- Added server-side maximum JPEG quality (%) setting alongside resolution, FPS, and bandwidth limits.
- Split frontend UI logic from `app.js` into focused modules (`state.js`, `audio.js`, `favorites.js`, `admin.js`, `ui-render.js`, `soundboard.js`, `p2p.js`, `updater.js`, `poke.js`, `screen-share.js`, `screen-worker.js`).

## [0.5.73] - 2027-01-02

### Changes
- Fixed screen sharing preview to support fullscreen viewing without cropping.
- Added separate application/game audio playback for screen shares without mixing in the microphone.
- Added fullscreen and close controls to the shared-screen preview.

## [0.5.72] - 2027-01-02

### Changes
- Added complete English and Polish translations for the screen-sharing button, preview, server settings, and error messages.

## [0.5.71] - 2027-01-02

### Changes
- Hotfix: screen-sharing frames no longer consume the general control-request rate limit, preventing repeated "Too many requests" errors during live sharing.

## [0.5.70] - 2027-01-02

### Changes
- Added screen sharing for desktop, display and application window capture with no time limit.
- Added server-controlled screen sharing limits: enabled state, maximum resolution, FPS and bandwidth.
- Added application/game audio sharing without mixing in the user's microphone.
- Added live screen-frame preview for users on the same voice channel.

## [0.5.69] - 2027-01-02

### Changes
- Hotfix: eliminated SpeechGuard microphone glitches; mic test and VAD now use the unguarded level, while SpeechGuard only controls gain without replacing audio samples

## [0.5.68] - 2027-01-02
### Changes
- Hotfix: fixed AGC and activated SpeechGuard in the real microphone processing pipeline, plus role-change translation

## [0.5.67] - 2027-01-02
### Changes
- Hotfix: added Lobby mode checkbox directly to the channel edit settings and kept it synchronized with channel permissions

## [0.5.66] - 2027-01-02
### Changes
- Hotfix: favorite server channels are joined directly during initial connection, without entering the default Lobby first

## [0.5.65] - 2027-01-02
### Changes
- Favorite server channel selection and lobby mode with server-wide speech blocking; default port changed to 9988

## [0.5.64] - 2026-12-31
- **Admin server settings:** Added server name and slot limit (`max_clients`) editing under **Admin → Server**, persisted to `server_info.json` and broadcast live to connected clients.
- **Channel context menu:** Added **Edit** to the channel right-click menu for users with channel edit permissions.
- **Favorites bar:** Added a toggleable **Favorites** bar — left-click connects or switches servers immediately, right-click opens edit/remove.
- **Channel chat label:** The channel chat tab and input placeholder now show the active channel name (e.g. `# Team Alpha`).
- **Localization & docs:** Completed EN/PL translations for codec labels, profile status, microphone button, and server settings notices, and updated the README screenshot and feature list.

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
