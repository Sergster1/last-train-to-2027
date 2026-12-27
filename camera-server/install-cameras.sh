#!/bin/bash
# Platform Camera, the two steps that need root. Run once, with nobody streaming or watching:
#   sudo bash install-cameras.sh [site.conf]
# 1. MediaMTX: a new config with cam/1 ... cam/20 and the control door for cameras.py on 127.0.0.1. The live and radio
#    links stay as they are. Restarts MediaMTX.
# 2. nginx: sends https://HOST/cam/ (and the one address /ai/look) to cameras.py on 127.0.0.1, with limits per visitor. Reloads nginx.
# At the end it offers to store an Anthropic API key for "AI on the host". Enter alone means no. Typing it shows nothing.
# It starts nothing else: cameras.py runs as the normal user. Both files are saved first and put back if anything goes
# wrong. Safe to run twice; run it again after changing cameras.json, the publish key or site.conf.
# "install-cameras.sh nginx-edit site.conf < site > new" only prints the changed nginx file (no root needed).
set -euo pipefail
umask 077
HERE=$(cd "$(dirname "$(readlink -f "$0")")" && pwd)
stop() { echo "Not done: $*" >&2; exit 1; }

ARG=${1:-}; EDIT=; if [ "$ARG" = nginx-edit ]; then EDIT=1; ARG=${2:-}; fi
CONF=
HOMEDIR=$(getent passwd "$(stat -c %u "$HERE")" | cut -d: -f6) || HOMEDIR=      # of the user the program belongs to
for f in "$ARG" "$HERE/site.conf" "$HERE/../site.conf" "$HOMEDIR/platform-camera/site.conf"; do
  if [ -z "$CONF" ] && [ -n "$f" ] && [ -f "$f" ]; then CONF=$(readlink -f "$f"); fi
done
[ -n "$CONF" ] || stop "there is no site.conf. Copy site.conf.example to site.conf and fill it in"
setting() {  # variable, name in site.conf, otherwise. Without starting other programs, so it is quick on a slow server.
  local line_ value_=
  if [ -n "$CONF" ] && [ -r "$CONF" ]; then
    while IFS= read -r line_ || [ -n "$line_" ]; do
      if [[ $line_ =~ ^\ *$2\ *=[[:space:]]*(.*)$ ]]; then value_=${BASH_REMATCH[1]}; value_=${value_%"${value_##*[![:space:]]}"}; fi
    done < "$CONF"
  fi
  printf -v "$1" '%s' "${value_:-$3}"
}
setting HOST host ""
[[ $HOST =~ ^[A-Za-z0-9][A-Za-z0-9.-]*$ ]] || stop "host in $CONF must be the name of your server"
setting SITE nginx_site "/etc/nginx/sites-available/$HOST"
setting BEFORE nginx_before "location / {"
setting YML mediamtx_config /etc/mediamtx.yml
setting MTX mediamtx_program /usr/local/bin/mediamtx
setting BACKUPS backups /root
setting RTSP rtsp_port 554; setting PAGE page_port 18770; setting RTMP rtmp_port 1935
for f in "$RTSP" "$PAGE" "$RTMP"; do [[ $f =~ ^[0-9]{1,5}$ ]] || stop "a port in $CONF is not a number"; done

zones() {
  cat <<'NGINX'
# BEGIN Platform Camera (install-cameras.sh)
limit_req_zone $binary_remote_addr zone=platform_camera:2m rate=20r/s;
limit_conn_zone $binary_remote_addr zone=platform_camera_conn:2m;
# END Platform Camera

NGINX
}
location() {
  cat <<'NGINX'
    # BEGIN Platform Camera (install-cameras.sh)
    # nginx takes the small requests in completely before cameras.py hears of them, so slow senders cost nothing.
    location ^~ /cam/ {
        COMMON
        client_max_body_size 48k;
        client_body_buffer_size 48k;
        client_body_timeout 15s;
    }
    # Photos go straight through, so a wrong key is refused before the picture is received. No temporary files.
    location = /cam/api/photo {
        COMMON
        client_max_body_size 7m;
        proxy_request_buffering off;
    }
    # AI on the host: one small picture. Answers 404 as long as the owner has not set it up.
    location = /ai/look {
        COMMON
        client_max_body_size 210k;
        proxy_request_buffering off;
    }
    # END Platform Camera

NGINX
}
common() {
  cat <<NGINX
        if (\$scheme != https) { return 301 https://\$host\$request_uri; }
        limit_req zone=platform_camera burst=100 nodelay;
        limit_conn platform_camera_conn 16;
        limit_req_status 429;
        limit_conn_status 429;
        proxy_pass http://127.0.0.1:$PAGE;
        proxy_http_version 1.1;
        proxy_set_header Host \$host;
        proxy_set_header Connection "";
        proxy_set_header X-Real-IP \$remote_addr;
        proxy_buffer_size 8k;
        proxy_buffers 16 8k;
        proxy_max_temp_file_size 0;
        proxy_connect_timeout 3s;
        proxy_send_timeout 65s;
        proxy_read_timeout 65s;
        # Visitors' addresses are not written down.
        access_log off;
        error_log /dev/null crit;
NGINX
}
nginx_edit() {  # old site on stdin, new one on stdout. Fails unless there is exactly one place to put it.
  local old; old=$(cat; echo x); old=${old%x}
  old=$(sed '/# BEGIN Platform Camera/,/# END Platform Camera/{/# END Platform Camera/{N;d};d}' <<< "${old%$'\n'}"; echo x); old=${old%x}
  [ "$(grep -cF -- "$BEFORE" <<< "$old")" = 1 ] || { echo "Expected exactly one line with '$BEFORE' (nginx_before in site.conf)." >&2; return 1; }
  ! grep -Eq 'location[^{]*/(cam|ai)(/| |\{)' <<< "$old" || { echo "There is already another /cam or /ai location." >&2; return 1; }
  local line part
  zones
  while IFS= read -r line; do
    if [[ $line == *"$BEFORE"* ]]; then
      while IFS= read -r part; do if [ "$part" = "        COMMON" ]; then common; else printf '%s\n' "$part"; fi; done < <(location)
    fi
    printf '%s\n' "$line"
  done <<< "${old%$'\n'}"
}
if [ -n "$EDIT" ]; then nginx_edit; exit; fi

[ "$EUID" = 0 ] || { echo "Run this with sudo."; exit 1; }

# ---- checks. Nothing is changed before all of these pass.
setting DATA data .; case $DATA in /*|?:*) ;; *) DATA=$(dirname "$CONF")/$DATA ;; esac
KEYS=$DATA/cameras.json
[ -f "$KEYS" ] || stop "$KEYS is missing. Make it first, as the normal user: python3 make_keys.py"
for f in "$SITE" "$YML" "$MTX" "$HERE/mediamtx_config.py" "$HERE/settings.py" "$HERE/make_keys.py" "$HERE/ai_host.py"; do [ -f "$f" ] || stop "$f is missing"; done
for c in nginx systemctl ss curl python3 runuser; do command -v "$c" >/dev/null || stop "the program $c is missing"; done
nginx -T 2>/dev/null | grep -E "^# configuration file .*/$(basename "$SITE")(:|$)" > /dev/null || stop "nginx does not use $SITE"
[ "$(stat -c %a "$KEYS")" = 600 ] || stop "others can read $KEYS (chmod 600)"
systemctl is-active --quiet mediamtx || stop "mediamtx is not running"
nginx -t 2>/dev/null || stop "nginx has a problem already, before any change: sudo nginx -t"

busy() {
  local who
  who=$(ss -Htn state established "( sport = :$RTMP )") || return 0
  [ -z "$who" ] || { echo "Somebody is connected to nginx-rtmp (port $RTMP): OBS or the radio is on."; return 0; }
  who=$(ss -Htn state established "( sport = :$RTSP )") || return 0
  [ -z "$who" ] || { echo "Somebody is watching (port $RTSP)."; return 0; }
  return 1
}
if busy; then stop "try again when nothing is streaming and nobody is watching"; fi

T=$(mktemp -d); trap 'rm -rf "$T"' EXIT; chmod 755 "$T"      # MediaMTX, as its own user, must be able to list the folder of its config (it watches it). The files in it stay closed (umask)
nginx_edit < "$SITE" > "$T/site" || stop "nginx was not changed"
python3 -B "$HERE/mediamtx_config.py" --config "$CONF" > "$T/yml" || stop "no MediaMTX config"
# Try the new config on spare ports first, as the user MediaMTX runs as. It should still be running after 3 s.
python3 -B "$HERE/mediamtx_config.py" --config "$CONF" --port 18554 --api-port 18997 > "$T/try.yml"
chown root:mediamtx "$T/try.yml"; chmod 640 "$T/try.yml"
code=0; (cd / && runuser -u mediamtx -- timeout 3 "$MTX" "$T/try.yml") > "$T/log" 2>&1 || code=$?
[ $code = 124 ] || { cat "$T/log"; stop "MediaMTX does not accept the new config"; }

# ---- change
SAVE=$BACKUPS/cameras-backup-$(date +%Y%m%d-%H%M%S); mkdir -m 700 "$SAVE"
cp -p "$SITE" "$SAVE/site"; cp -p "$YML" "$SAVE/mediamtx.yml"
status() { curl -sk -m 8 -o /dev/null -w '%{http_code}' --resolve "$HOST:443:127.0.0.1" "https://$HOST$1" "${@:2}" || true; }
FRONT=$(status /)
undo() {
  trap - ERR; set +e
  echo "FAILED at line $1. Putting everything back."
  cat "$SAVE/site" > "$SITE"; cat "$SAVE/mediamtx.yml" > "$YML"
  nginx -t 2>/dev/null && systemctl reload nginx
  systemctl restart mediamtx
  sleep 2; systemctl is-active nginx mediamtx
  exit 1
}
busy && stop "somebody just started streaming or watching; nothing was changed"
trap 'undo $LINENO' ERR
cat "$T/site" > "$SITE"              # "cat >" keeps owner and permissions
nginx -t 2> "$T/log" || { cat "$T/log"; false; }
systemctl reload nginx
cat "$T/yml" > "$YML"
systemctl restart mediamtx
sleep 2
systemctl is-active --quiet mediamtx
ss -Htlnp "( sport = :$RTSP )" | grep mediamtx > /dev/null
[ "$(status /)" = "$FRONT" ] || { echo "The front page answers differently than before."; false; }
# 502 is right while cameras.py is off, 200 while it is on. The 300 KB body shows that nginx passes photos on.
page=$(status /cam/); [[ $page = 502 || $page = 200 ]] || { echo "/cam/ answers $page"; false; }
head -c 300000 /dev/zero > "$T/body"
photo=$(status /cam/api/photo -X PUT -H 'Expect:' --data-binary "@$T/body"); [[ $photo = 502 || $photo = 401 ]] || { echo "A photo would get $photo"; false; }
trap - ERR

echo "DONE. https://$HOST/cam/ opens as soon as cameras.py runs."
echo "Undo:"
echo "  sudo sh -c 'cat $SAVE/site > $SITE; cat $SAVE/mediamtx.yml > $YML'"
echo "  sudo nginx -t && sudo systemctl reload nginx && sudo systemctl restart mediamtx"
if [ -t 0 ] && [ ! -e "$DATA/ai_key" ]; then
  echo
  echo "Optional: AI cameraman for guests you trust, paid by you. Limits and times are in $CONF."
  # As the owner of cameras.json, so that only this user (cameras.py) can read the file. The key passes through no command line.
  runuser -u "$(stat -c %U "$KEYS")" -- env PLATFORM_CAMERA_CONF="$CONF" python3 -B "$HERE/make_keys.py" --ai-key || true
fi
