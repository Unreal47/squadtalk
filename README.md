# SquadTalk

<img width="1493" height="640" alt="squadtalk" src="https://github.com/user-attachments/assets/6a8663b3-33b1-42f6-b344-fc74846dbe4e" />

**Fast, focused voice communication for teams and gaming squads.** SquadTalk is a lightweight desktop voice app built with Rust and Tauri. It combines dedicated voice servers, private P2P rooms, channel-based organization, and a clear native interface without the overhead of a web messenger.

## Why SquadTalk

- **Choose the voice server you trust** - host a dedicated server on Windows or Linux and control channels, roles, passwords, limits, and access.
- **Connect exactly where you want** - save servers in Favorites and set a preferred channel for direct entry on every connection.
- **Lobby and room control** - create waiting rooms where nobody can speak, assign members and guests to separate channels, and set channel passwords and user limits.
- **Low-latency voice** - clear mute/deafen controls, voice activity detection, microphone noise suppression, automatic gain control, push-to-talk, and a system tray.
- **Channel and server chat** - searchable server history and separate channel conversations.
- **Private P2P rooms** - join or create end-to-end-encrypted P2P rooms with invite codes.
- **Screen sharing** - share a display or application window at up to 60 FPS using native Windows Graphics Capture, D3D11 GPU scaling, Media Foundation H.264 encoding, WebCodecs decoding over binary QUIC streams, `LIVE` channel indicators, fullscreen preview, and Windows per-application/game audio isolation (excluding SquadTalk so users never hear themselves).
- **Native moderation** - role and group permissions, kick, ban, timeout, mute, deafen, moving users, and owner-controlled server settings.
- **Portable P2P and dedicated server modes** - use a small peer-to-peer room for quick calls or a persistent server for a community or team.
- **English and Polish interface** - runtime language switching.

## Privacy and integrity

- Dedicated-server connections use QUIC with TLS 1.3.
- P2P voice is end-to-end encrypted with X25519 key exchange and ChaCha20-Poly1305.
- Favorites can pin a server TLS certificate fingerprint.
- Release binaries include SHA-256 checksums and Ed25519 signatures.
- Updates are checked and installed explicitly; SquadTalk does not force background updates.

## Getting started

1. Download the desktop client or server binary from the latest [GitHub Release](https://github.com/Unreal47/squadtalk/releases/latest).
2. For a dedicated server, follow [SERVER.md](SERVER.md) on Windows or Linux.
3. Open SquadTalk, enter the server address, and connect.
4. Use the channel tree to join a voice room. Add the server and preferred channel to Favorites for faster entry next time.

For testing, you can connect to the public test server:

```text
relay.squadtalk.eu:9988
```

## Server administration

Server owners can:

- set the server name and maximum user count,
- enable or disable screen sharing and set maximum resolution, FPS, quality, and bandwidth,
- create channels, subchannels, passwords, limits, and lobby rooms,
- manage Owner, Administrator, Moderator, Member, and Guest access,
- assign per-channel permissions,
- rotate the owner token and review audit activity.

The default server channel must remain accessible to users who connect. Restricted channels can be granted to roles or selected groups.

## Support

[![Buy Me a Coffee](https://img.shields.io/badge/Buy%20Me%20a%20Coffee-FFDD00?style=for-the-badge&logo=buy-me-a-coffee&logoColor=black)](https://buymeacoffee.com/squadtalk)
