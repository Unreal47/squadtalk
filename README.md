<img width="1493" height="640" alt="squadtalk" src="https://github.com/user-attachments/assets/6a8663b3-33b1-42f6-b344-fc74846dbe4e" />

# SquadTalk

**Crisp team voice without the bloat.** SquadTalk is a lightweight desktop voice client built with **Rust** and **Tauri v2**, designed for squads, gaming sessions, and focused calls where low latency, clear audio controls, and a clutter-free interface matter more than corporate feature creep.

Instead of burying essentials inside sluggish web wrappers or interrupting a session with background popups, SquadTalk keeps the workflow fast and predictable.

<img width="982" height="936" alt="image" src="https://github.com/user-attachments/assets/29645eea-ae04-4b3a-a087-cb4fdc1e480b" />

## Why SquadTalk

* **Fast room entry:** Join relay-backed rooms quickly without wrestling with heavy menus. *(Note: P2P mode is currently in **alpha**, and the **relay-to-P2P bridge is still WIP**.)*
* **Focused settings & audio:** A wide, near-fullscreen settings view inside the main window with a 2-column audio layout and an uncluttered status bar.
* **System tray ergonomics:** Quick mute and deafen toggles right from the tray so you stay in control during matches or calls.
* **Deliberate update flow:** Manual update checks and release-driven upgrades keep background network surprises out of your session.
* **Native Rust foundation:** Built on Tauri v2 for responsive UI behavior and straightforward local tooling.

## Security & Hardening

* **Encrypted transport:** Voice and signaling paths are designed around modern transport security (including QUIC / TLS 1.3-class session protection where configured on the relay stack).
* **Strict IPC surface:** Only explicitly registered Tauri commands are exposed to the UI, keeping native capabilities scoped instead of granting broad shell access.
* **External URL guardrails:** Outbound links (such as support pages) are routed through a dedicated `open_external_url` handler that validates URL schemes (`http`/`https`) before invoking the OS opener, avoiding unchecked WebView navigation.
* **Integrity & release verification:** Release pipelines pair binaries with SHA-256 checksums and version checks across workspace/crate metadata and Tauri configuration.
* **No forced background auto-updates:** Startup update polling is kept off by default so unverified network states or API rate limits cannot stall the UI; updates remain an explicit user action.

## Getting Started

1. **Host a dedicated server:** You need a **SquadTalk server** hosted on **Windows or Linux**. Grab the server binary from **Releases** (or build it from source with `cargo build --release -p server`) and run it on a reachable machine.
2. **Download the client:** Grab the latest desktop build or installer from **Releases** (e.g., `v0.3.5`).
3. **Configure audio:** Launch **SquadTalk**, pick your input/output devices in **Settings → Audio**, and verify mute/deafen controls.
4. **Join a room:** Connect using your relay room code (or try the **alpha** P2P invite flow) and check for new builds manually when you are ready.

> **Status & Notes:**
> * **P2P** support is currently in **alpha** — expect rough edges depending on your network/NAT setup. The **relay-to-P2P** handoff is still **WIP**.
> * Security posture depends on your deployment — always verify SHA-256 checksums from official releases and run trusted relay endpoints.

## Support

If SquadTalk is useful for you and you'd like to support ongoing development, you can buy me a coffee:

[![Buy Me a Coffee](https://img.shields.io/badge/Buy%20Me%20a%20Coffee-FFDD00?style=for-the-badge&logo=buy-me-a-coffee&logoColor=black)](https://buymeacoffee.com/squadtalk)
