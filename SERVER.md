# SquadTalk Server Setup (Windows & Linux)

This guide covers installing, configuring, running, and updating the dedicated **SquadTalk** server (`squadtalk-server`) on **Windows** and **Linux**.

---

## Requirements & Networking

* **Protocol & Port:** SquadTalk uses **QUIC over UDP**.
  * **Dedicated server default:** `9987/udp` (configurable via `BIND_ADDR`).
  * **P2P Relay mode (`--relay`) default:** `8799/udp`.
* **Firewall / Port Forwarding:** Make sure incoming **UDP** traffic on your chosen port (default `9987/udp`) is allowed in your OS firewall and forwarded on your router/VPS security group.

---

## Option 1: Windows Installation

### 1. Download or Build

* **From GitHub Releases (recommended):**
  Download `squadtalk-server-v<version>-windows-x64.exe` from the [Releases](../../releases) page and rename it to `squadtalk-server.exe` inside a dedicated folder, e.g. `C:\SquadTalkServer\`.
* **From Source (requires Rust):**
  ```powershell
  git clone https://github.com/Unreal47/squadtalk.git
  cd squadtalk
  cargo build --release -p server
  # Binary will be at target\release\squadtalk-server.exe
  ```

### 2. Open the UDP Firewall Port

Run PowerShell **as Administrator**:

```powershell
New-NetFirewallRule -DisplayName "SquadTalk Server (UDP 9987)" `
  -Direction Inbound -Protocol UDP -LocalPort 9987 -Action Allow
```

### 3. Run the Server

```powershell
cd C:\SquadTalkServer
.\squadtalk-server.exe 0.0.0.0:9987 C:\SquadTalkServer\data
```

* First argument (`0.0.0.0:9987`): bind IP and UDP port (default `0.0.0.0:9987`).
* Second argument (`C:\SquadTalkServer\data`): directory where configuration, certificates, channels, and logs are stored (default `.`).

On first startup, the server generates `admin_token.txt`, `server_info.json`, `channels.json`, and its TLS certificate (`server_cert.der` / `server_key.der`), and prints the owner token in the console.

### 4. Auto-Start on Boot (Optional — Task Scheduler)

Run PowerShell **as Administrator** to start the server automatically at system startup:

```powershell
$action = New-ScheduledTaskAction -Execute "C:\SquadTalkServer\squadtalk-server.exe" `
  -Argument "0.0.0.0:9987 C:\SquadTalkServer\data" `
  -WorkingDirectory "C:\SquadTalkServer"
$trigger = New-ScheduledTaskTrigger -AtStartup
$principal = New-ScheduledTaskPrincipal -UserId "SYSTEM" -LogonType ServiceAccount -RunLevel Highest
Register-ScheduledTask -TaskName "SquadTalkServer" -Action $action -Trigger $trigger -Principal $principal
```

---

## Option 2: Linux Installation (Ubuntu / Debian / systemd)

### 1. Download or Build

* **From GitHub Releases (recommended):**
  ```bash
  sudo mkdir -p /opt/squadtalk /var/lib/squadtalk
  cd /opt/squadtalk
  # Replace <TAG> with the latest release tag, e.g. v0.5.64
  sudo curl -fL -o squadtalk-server "https://github.com/Unreal47/squadtalk/releases/download/<TAG>/squadtalk-server-<TAG>-linux-amd64"
  sudo chmod +x /opt/squadtalk/squadtalk-server
  ```
* **From Source (requires Rust):**
  ```bash
  git clone https://github.com/Unreal47/squadtalk.git
  cd squadtalk
  cargo build --release -p server
  sudo mkdir -p /opt/squadtalk /var/lib/squadtalk
  sudo cp target/release/squadtalk-server /opt/squadtalk/squadtalk-server
  sudo chmod +x /opt/squadtalk/squadtalk-server
  ```

### 2. Create a Service User & Permissions

```bash
sudo useradd --system --no-create-home --shell /usr/sbin/nologin squadtalk || true
sudo chown -R squadtalk:squadtalk /opt/squadtalk /var/lib/squadtalk
```

### 3. Open the UDP Firewall Port

* **UFW (Ubuntu / Debian):**
  ```bash
  sudo ufw allow 9987/udp
  ```
* **firewalld (RHEL / Rocky / Alma / Fedora):**
  ```bash
  sudo firewall-cmd --permanent --add-port=9987/udp
  sudo firewall-cmd --reload
  ```

### 4. Create a `systemd` Service

Create `/etc/systemd/system/squadtalk-server.service`:

```ini
[Unit]
Description=SquadTalk Dedicated Voice Server
After=network-online.target
Wants=network-online.target

[Service]
Type=simple
User=squadtalk
Group=squadtalk
WorkingDirectory=/var/lib/squadtalk
ExecStart=/opt/squadtalk/squadtalk-server 0.0.0.0:9987 /var/lib/squadtalk
Restart=always
RestartSec=3
Environment=SQUADTALK_LANG=en
# Optional: override generated admin token
# Environment=VOICEAPP_ADMIN_TOKEN=your-secret-token
# Optional: limit connections per IP
# Environment=SQUADTALK_MAX_CONNS_PER_IP=10

[Install]
WantedBy=multi-user.target
```

Enable and start the service:

```bash
sudo systemctl daemon-reload
sudo systemctl enable --now squadtalk-server
sudo systemctl status squadtalk-server
```

View logs and find your initial owner token:

```bash
journalctl -u squadtalk-server -f
sudo cat /var/lib/squadtalk/admin_token.txt
```

---

## Claiming Server Ownership & Initial Setup

1. Connect to your server from the **SquadTalk** desktop client (`<SERVER_IP>:9987`).
2. Click **Admin** in the top bar (or right-click the server in the channel tree → **Log in as Admin…**).
3. Paste the token from the server console or `admin_token.txt`.
4. Your client identity (`identity.key`) is saved as **Owner** in `admins.json`.
5. Open **Admin → Server** to change the **Server name**, **Slot count** (up to `500`), rotate the owner token, or install server updates.

---

## Configuration Reference

### Environment Variables

| Variable | Default | Description |
| --- | --- | --- |
| `SQUADTALK_LANG` | `en` | Server log and notice language (`en` or `pl`). |
| `VOICEAPP_ADMIN_TOKEN` | *(auto-generated)* | Fixed owner token instead of reading/generating `admin_token.txt`. |
| `SQUADTALK_MAX_CONNS_PER_IP` | *(built-in default)* | Maximum concurrent connections allowed from a single IP address. |

### Data Directory Files

| File | Purpose |
| --- | --- |
| `server_info.json` | Server `name`, `info` description, `max_clients` (up to `500`), and optional `password`. |
| `admin_token.txt` | Owner login token (automatically created if missing). |
| `channels.json` | Persisted channel tree, passwords, limits, and permissions. |
| `groups.json` | Permission groups and per-identity group memberships. |
| `admins.json` | Persisted roles (`Owner`, `Administrator`, `Moderator`) mapped to client identities. |
| `bans.json` | Banned IPs and client identity IDs. |
| `admin_audit.json` | Administrative action audit log. |
| `server_cert.der` / `server_key.der` | Auto-generated QUIC TLS 1.3 certificate and private key. |

---

## Updating the Server

* **From the SquadTalk client (Owner only):** Open **Admin → Server → Update server**. The server downloads, verifies (SHA-256 + Ed25519 signature), replaces the binary, and restarts.
* **From CLI:**
  ```bash
  ./squadtalk-server --check-update
  ./squadtalk-server --update
  ```
* **Linux helper script:** See [`scripts/squadtalk-relay-update.sh`](scripts/squadtalk-relay-update.sh) for an example `systemd` update script.

---

## Optional: Running a P2P Relay Node

To host only a P2P hole-punching / fallback relay (instead of a dedicated voice server):

```bash
./squadtalk-server --relay 0.0.0.0:8799
```

Open `8799/udp` in your firewall when running `--relay`.
