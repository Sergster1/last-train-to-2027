#!/bin/bash
# RTSP links for VRChat, run with sudo from ~/rtsp-setup on the VPS:
#   rtspt://radio.example.org/live   = OBS   (nginx-rtmp stream "test")
#   rtspt://radio.example.org/radio  = radio (nginx-rtmp stream "radio")
# MediaMTX serves RTSP over TCP on port 554. Per link, a small ffmpeg copies the stream out of nginx
# (no re-encoding) while someone is watching. nginx and OBS are not touched. Safe to run twice.
# "install-rtsp.sh config PORT" only prints the config (used for testing, no root needed).
set -euo pipefail
SUM=cd82c51ba450f2a495a54e3a2780c63cfe06fc2686ef453171b71759f1c30bbc   # mediamtx_v1.23.0_linux_amd64.tar.gz
KEYFILE=/home/you/radio/publish_key

path() {  # link name, nginx stream name, port
  cat <<EOF
  $1:
    runOnDemand: ffmpeg -nostdin -loglevel error -rw_timeout 8000000 -fflags nobuffer -probesize 5000000 -analyzeduration 4000000 -i rtmp://127.0.0.1:1935/$(cat $KEYFILE)/$2 -map 0:v:0 -map 0:a:0 -c copy -f rtsp -rtsp_transport tcp rtsp://127.0.0.1:$3/$1
    runOnDemandRestart: yes
    runOnDemandCloseAfter: 10s
EOF
}
config() {  # port
  cat <<EOF
# Written by install-rtsp.sh. Contains the private publish name: keep this file unreadable to others.
logLevel: info
logDestinations: [stdout]
rtsp: yes
rtspTransports: [tcp]
rtspAddress: 0.0.0.0:$1
rtmp: no
hls: no
webrtc: no
srt: no
moq: no
authInternalUsers:
- user: any        # everyone may watch
  pass:
  ips: []
  permissions:
  - action: read
- user: any        # only this server may publish
  pass:
  ips: [127.0.0.1]
  permissions:
  - action: publish
paths:
EOF
  path live "${LIVE_STREAM:-test}" "$1"
  path radio radio "$1"
}
if [ "${1:-}" = config ]; then config "$2"; exit; fi

[ "$EUID" = 0 ] || { echo "Run this with sudo."; exit 1; }
cd "$(dirname "$(readlink -f "$0")")"
trap 'echo "FAILED at line $LINENO. nginx and OBS were not touched."' ERR

T=$(mktemp -d); trap 'rm -rf "$T"' EXIT
cp dl/mediamtx_v1.23.0_linux_amd64.tar.gz "$T/m.tgz"
echo "$SUM  $T/m.tgz" | sha256sum -c --quiet -
tar xzf "$T/m.tgz" -C "$T" mediamtx
install -o root -g root -m 755 "$T/mediamtx" /usr/local/bin/mediamtx

id mediamtx >/dev/null 2>&1 || useradd --system --no-create-home --home-dir /nonexistent --shell /usr/sbin/nologin mediamtx
install -o root -g mediamtx -m 640 /dev/null /etc/mediamtx.yml
config 554 > /etc/mediamtx.yml

cat > /etc/systemd/system/mediamtx.service <<'EOF'
[Unit]
Description=MediaMTX (RTSP links for VRChat)
After=network-online.target nginx.service
Wants=network-online.target

[Service]
User=mediamtx
Group=mediamtx
ExecStart=/usr/local/bin/mediamtx /etc/mediamtx.yml
Restart=on-failure
RestartSec=5
AmbientCapabilities=CAP_NET_BIND_SERVICE
CapabilityBoundingSet=CAP_NET_BIND_SERVICE
NoNewPrivileges=true
ProtectSystem=strict
ProtectHome=true
PrivateTmp=true
PrivateDevices=true
MemoryMax=400M

[Install]
WantedBy=multi-user.target
EOF
systemctl daemon-reload
systemctl enable --quiet mediamtx
systemctl restart mediamtx
ufw allow 554/tcp comment 'RTSP for VRChat' >/dev/null
sleep 2
systemctl is-active --quiet mediamtx
ss -tlnp | grep -q ':554 .*mediamtx'
echo "DONE"
echo "OBS:   rtspt://radio.example.org/live"
echo "Radio: rtspt://radio.example.org/radio"
echo "Remove: sudo systemctl disable --now mediamtx && sudo ufw delete allow 554/tcp"
