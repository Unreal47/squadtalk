<img width="1493" height="640" alt="squadtalk" src="https://github.com/user-attachments/assets/6a8663b3-33b1-42f6-b344-fc74846dbe4e" />

**Crisp team voice without the bloat.** SquadTalk is a lightweight desktop voice client built with **Rust** and **Tauri v2**, designed for squads, gaming sessions, and focused calls where low latency, clear audio controls, and a clutter-free interface matter more than corporate feature creep.

Instead of burying essentials inside sluggish web wrappers or interrupting a session with background popups, SquadTalk keeps the workflow fast and predictable.

![SquadTalk main interface](docs/screenshots/squadtalk-ui-preview.png)

## Why SquadTalk

* **Fast room entry:** Join dedicated-server rooms or use P2P invite codes without wrestling with heavy menus.
* **Focused settings & audio:** A wide, near-fullscreen settings view inside the main window with a 2-column audio layout and an uncluttered status bar.
* **System tray ergonomics:** Quick mute and deafen toggles right from the tray so you stay in control during matches or calls.
* **Deliberate update flow:** Manual update checks and release-driven upgrades keep background network surprises out of your session.
* **Native Rust foundation:** Built on Tauri v2 for responsive UI behavior and straightforward local tooling.

## What's New in v0.5

* **Roles, groups, and channel permissions:** Owner, Administrator, Moderator and User roles plus configurable permission groups with per-channel group access; members of restricted channels stay hidden from unauthorized users.
* **Server administration:** Edit server name and slot limit (up to 500 concurrent users) directly from **Admin → Server**, alongside owner-only role changes, token rotation, unbans and audit logs.
* **Channel management & quick editing:** Create categories and subchannels, set passwords and user limits, and right-click any channel to edit it directly.
* **Channel-aware chat:** The channel chat tab and message box show the active channel name (e.g. `# Team Alpha`), with searchable server and channel history.
* **Quick Favorites bar:** Toggle **Favorites** in the top bar — left-click a saved server to connect or switch immediately, right-click to edit nickname, password, TLS pin, or startup auto-connect.
* **Decibel VAD & audio ergonomics:** Decibel-scale voice activation threshold and responsive microphone meters, RNNoise suppression, AGC, local Soundboard, and quick mute/sound-off tray toggles.
* **Performance panel & 500-user scaling:** Delta state synchronization for up to 500 users and an optional **Performance** panel showing live client and server CPU, memory, ping and packet loss.
* **Moderation & social:** Kick, ban, timeout, warning, server mute/deafen, poke alerts, plus local profiles, statuses, avatars, friends and blocked lists.
* **Full EN/PL localization:** Runtime language switching for UI, tray, and server notices, with support for external `locales/*.json` packs.
* **Signed server updates:** Linux and Windows server releases include SHA-256 checksums and Ed25519 signatures; update installation remains limited to the server Owner.

## Security & Hardening

* **Encrypted transport:** Relay connections use QUIC with TLS 1.3 and certificate pinning for favorites. P2P voice is end-to-end encrypted with X25519 key exchange and ChaCha20-Poly1305.
* **Strict IPC surface:** Only explicitly registered Tauri commands are exposed to the UI, keeping native capabilities scoped instead of granting broad shell access.
* **External URL guardrails:** Outbound links (such as support pages) are routed through a dedicated `open_external_url` handler that validates URL schemes (`http`/`https`) before invoking the OS opener, avoiding unchecked WebView navigation.
* **Integrity & release verification:** Release pipelines pair binaries with SHA-256 checksums and Ed25519 signatures, plus version checks across workspace/crate metadata and Tauri configuration.
* **No forced background auto-updates:** Startup update polling is kept off by default so unverified network states or API rate limits cannot stall the UI; updates remain an explicit user action.

## Getting Started

1. **Host a dedicated server:** You need a **SquadTalk server** hosted on **Windows or Linux**. Grab the server binary from **Releases** (or build it from source with `cargo build --release -p server`) and follow the step-by-step [Server Setup Guide](SERVER.md).
2. **Download the client:** Grab the latest desktop build or installer from **Releases** (currently `v0.5.67`).
3. **Configure audio:** Launch **SquadTalk**, pick your input/output devices in **Settings → Audio**, and verify mute/deafen controls.
4. **Join a room:** Connect using a relay room code or create/join an end-to-end-encrypted P2P room with an invite code.

> **Status & Notes:**
> * Security posture depends on your deployment — always verify SHA-256 checksums from official releases and run trusted relay endpoints.
> * Disconnect from the current dedicated-server or P2P session before connecting in the other mode.

### Server owner

Connect to the server and enter the administrator token shown in the server GUI or stored in `admin_token.txt`. The server saves the owner role against the client's verified identity, so subsequent connections and owner actions do not require the token. Keep the client's `identity.key` private and backed up; losing it creates a new identity. The token can still grant owner access to other identities, so keep it secret and rotate it if necessary. Token-free owner actions require an updated server and client.

Channels remain visible to everyone, but their member lists and counts are hidden from users without channel access. Server-wide chat remains public. Update both the server and client for this behavior.

### Groups and permissions

The administration panel lets users with the group-management permission create groups, configure their permissions, and assign multiple groups to connected users. Assignments are saved by client identity in the server's `groups.json`. A user with no assigned group or built-in role receives the editable Guest group's permissions; assigning a group replaces Guest, and removing all groups restores it. Assigned groups' permissions are combined. Existing Moderator, Administrator and Owner roles keep their built-in permissions; Owner alone manages built-in roles, the owner token and server updates.

A group manager may only create, edit, or assign groups strictly below their own effective permissions, and may not alter their own permissions or those of an equal or more privileged user. Owner is exempt. To delete a group, first remove its user assignments and channel access; users must be connected to change their assignments in the panel.

Channel access is granted by the existing minimum role **or** membership in any selected group; ordinary channel permission switches still apply. For example, to restrict a channel to Member and Owner, set its minimum role to Owner and allow Member under “Channel group access”. If the minimum role is User, selecting groups does not restrict access. These rules also determine whose channel members are visible. Users who lose access to their channel are moved to the default channel; if they cannot access it, they are disconnected. The default channel must also be accessible to connect. Both client and server must be updated for group management.

### Performance panel
The **Performance** button in the top bar shows or hides live statistics: CPU, memory, ping, voice loss and traffic of the app. The Owner and Administrators also see the server's CPU, memory, voice traffic, dropped packets and client ping. Nothing is polled while the panel is hidden.

## Support

If SquadTalk is useful for you and you'd like to support ongoing development, you can buy me a coffee:

[![Buy Me a Coffee](https://img.shields.io/badge/Buy%20Me%20a%20Coffee-FFDD00?style=for-the-badge&logo=buy-me-a-coffee&logoColor=black)](https://buymeacoffee.com/squadtalk)
