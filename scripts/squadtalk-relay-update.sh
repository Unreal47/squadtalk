#!/usr/bin/env bash
set -euo pipefail

BIN="/opt/squadtalk/squadtalk-server"
SERVICE="squadtalk-relay.service"

if ! "$BIN" --check-update | grep -q "UPDATE_AVAILABLE"; then
  exit 0
fi

systemctl stop "$SERVICE"
"$BIN" --update
systemctl start "$SERVICE"
systemctl is-active --quiet "$SERVICE"
echo "[squadtalk-relay] updated and restarted"