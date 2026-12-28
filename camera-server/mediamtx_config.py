#!/usr/bin/env python3
"""Prints the MediaMTX 1.23 config: the two public links as before, plus the private camera paths.

    python3 mediamtx_config.py [--config site.conf] [--port N --api-port N]

Who may do what (MediaMTX goes through the users from the top; the first one that fits lets the request in):
  anyone           watch   live, radio
  this server      watch   cam/1 ... cam/20        (the radio screen, previews)
  this server      publish live, radio             (the ffmpeg relays below)
  cameras.py       control MediaMTX, only from this server and with the "api" key of cameras.json
Cameras are not in this file. cameras.py adds "camN may publish cam/N, nothing else" while the program runs, for those
who have a ticket or were accepted, and takes it away again. So nobody can send video unless cameras.py let them in.
Everything else is refused, and other path names do not exist. Keys are stored as sha256 in base64: 120 random bits
cannot be guessed back from that. Hashes need the "basic" login method, which is the default (not "digest").
"""
import argparse
import base64
import hashlib
import json
import os
import re

import settings

PUBLIC = "~^(live|radio)$"
CAMERAS = "~^cam/([1-9]|1[0-9]|20)$"
HERE_ONLY = ["127.0.0.1"]


def hashed(key):
    return "sha256:" + base64.b64encode(hashlib.sha256(key.encode()).digest()).decode()


def users(keys):
    """(user, password, addresses, [(action, path)]) in the order MediaMTX tries them."""
    return [("any", "", [], [("read", PUBLIC)]),
            ("any", "", HERE_ONLY, [("read", CAMERAS), ("publish", PUBLIC)]),
            ("desk", hashed(keys["api"]), HERE_ONLY, [("api", "")])]


def config(keys, publish_key, port, live_stream="test", api_port=9997, rtmp_port=1935):
    out = [f"""\
# Written by install-cameras.sh. Contains the private publish name: keep this file unreadable to others.
# Below "error" the log would keep the address of everybody who watches or sends.
logLevel: error
logDestinations: [stdout]
rtsp: yes
rtspTransports: [tcp]
rtspAddress: 0.0.0.0:{port}
rtspAuthMethods: [basic]
api: yes
apiAddress: 127.0.0.1:{api_port}
rtmp: no
hls: no
webrtc: no
srt: no
moq: no
authMethod: internal
authInternalUsers:
"""]
    for user, password, addresses, may in users(keys):
        out.append(f"- user: {user}\n  pass: {json.dumps(password) if password else ''}".rstrip() +
                   f"\n  ips: [{', '.join(addresses)}]\n  permissions:\n")
        out += [f"  - action: {action}\n" + (f"    path: '{path}'\n" if path else "") for action, path in may]
    out.append("paths:\n")
    for link, stream in (("live", live_stream), ("radio", "radio")):
        out.append(f"""\
  {link}:
    runOnDemand: ffmpeg -nostdin -loglevel error -rw_timeout 8000000 -fflags nobuffer -probesize 5000000 -analyzeduration 4000000 -i rtmp://127.0.0.1:{rtmp_port}/{publish_key}/{stream} -map 0:v:0 -map 0:a:0 -c copy -f rtsp -rtsp_transport tcp rtsp://127.0.0.1:{port}/{link}
    runOnDemandRestart: yes
    runOnDemandCloseAfter: 10s
""")
    # The senders say themselves which sound belongs to which picture. Else MediaMTX goes by when both arrive: 0.08 to 0.2 s off, more on a
    # bad line. cameras.py sets the same in a MediaMTX that was installed without it (video_server.py)
    out.append(f"  '{CAMERAS}':\n    source: publisher\n    maxReaders: 8\n    useAbsoluteTimestamp: yes\n")
    return "".join(out)


def main():
    p = argparse.ArgumentParser(description="Print the MediaMTX config")
    p.add_argument("--config", help="site.conf")
    p.add_argument("--port", type=int, help="instead of rtsp_port, for a trial")
    p.add_argument("--api-port", type=int, help="instead of api_port, for a trial")
    a = p.parse_args()
    site = settings.read(a.config)
    try:
        with open(os.path.join(site.data, "cameras.json"), encoding="utf-8") as f:
            keys = json.load(f)
        with open(site.publish_key_file, encoding="utf-8") as f:
            publish_key = f.read().strip()
    except OSError as e:
        raise SystemExit(f"{e.filename}: {e.strerror}") from None
    if not re.fullmatch(r"[A-Za-z0-9_-]+", publish_key):
        raise SystemExit("the publish key file does not look right")
    if not re.fullmatch(r"[A-Z2-9]{24}", keys.get("api", "")):
        raise SystemExit("cameras.json has no key for the video server yet. Run make_keys.py, it adds one")
    print(config(keys, publish_key, a.port or site.rtsp_port, site.obs_stream, a.api_port or site.api_port, site.rtmp_port), end="")


if __name__ == "__main__":
    main()
