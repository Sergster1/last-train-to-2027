#!/usr/bin/env python3
"""A server on this PC with pretend cameras and people who ask to join, to try the director page:
    python tests/fake_cameras.py [--port 18770] [--guests 14]
Everything lives in a temporary folder. The director key is written to KEY.txt in it."""
import hashlib
import http.client
import json
import os
import secrets
import subprocess
import sys
import tempfile
import threading
import time
import urllib.parse

HERE = os.path.dirname(os.path.abspath(__file__))
TOP = os.path.dirname(HERE)
sys.path[:0] = [TOP, HERE]
import make_keys                                                            # noqa: E402
import pretend_api                                                          # noqa: E402
import pretend_mediamtx                                                     # noqa: E402


def option(name, otherwise):
    return int(sys.argv[sys.argv.index(name) + 1]) if name in sys.argv else otherwise


PORT, GUESTS = option("--port", 18770), option("--guests", 14)
ROOMS = [(1, "Eastern countdown rooftop", "Tester", -18, 30), (3, "Tokyo bar 居酒屋", "Mochi", -31, 29.7),
         (4, "<b>Overflow</b> 2 & friends", "a rather long name here", -4, 30)]
PEOPLE = [("Kiwi", "Beach fireworks", "PC, good GPU"), ("<img src=x onerror=alert(1)>", "'\"><script>alert(1)</script>", "</title>&amp;"),
          ("Nachtzug", "Berlin overflow", ""), ("みかん", "東京 居酒屋", "日本語でもいい？"), ("مصور", "غرفة", "right to left"),
          ("I am NEON-OWL-42", "pretends to be a code", ""), ("WWWWWWWWWWWWWWWWWWWWWWWW", "W" * 40, "W" * 80), ("Pixel", "Concert front row", "at the concert"),
          ("P1xel", "Concert, balcony", "a name that looks the same")] + [(f"Guest {i}", f"Room {i}", "") for i in range(10, 40)]


def picture(n, w, h, kind="mjpeg", at=0):
    return subprocess.run(["ffmpeg", "-loglevel", "error", "-threads", "1", "-f", "lavfi", "-i",
                           f"gradients=s={w}x{h}:seed={n * 7}:c0=0x{'ae5679 76e2d1 f46a68 302957'.split()[n % 4]}:c1=0x191b38:x0={at * 9 % w}:y0=0:n=2,"
                           f"drawgrid=w={w // 8}:h={h // 6}:c=white@0.15", "-frames:v", "1", "-c:v", kind, "-f", "image2pipe", "pipe:1"],
                          capture_output=True).stdout


def ask(method, path, body=None, auth="", ip="127.0.0.1"):
    c = http.client.HTTPConnection("127.0.0.1", PORT, timeout=20)
    c.request(method, path if path[0] == "/" else "/cam/" + path, json.dumps(body) if isinstance(body, dict) else body, {"Authorization": auth, "X-Real-IP": ip})
    r = c.getresponse()
    return r.status, json.loads(r.read())


def camera(n, key, instance, operator, db, fps):
    ticket, i, asked, shots = f"Ticket {n}-{key}", 0, None, [picture(n, 320, 180, at=i) for i in range(3)]
    ask("POST", "api/hello", {"instance": instance, "operator": operator, "version": "1.0.0-beta.2"}, ticket)
    while True:
        code, d = ask("POST", "api/beat", {"state": "sending" if fps else "idle", "fps": fps, "kbps": 2950, "audio_db": db + i % 5, "music_warning": n == 4,
                                                 **({"pause": True} if n == 5 else {"place": "invite+"} if n == 1 else {}), **({"aboard": n * 7 % 41, "ride": f"{n % 9:016x}"} if n != 3 else {})}, ticket)
        if code == 401:
            return print("camera", n, "is out")
        if fps and i % 2 == 0 and d.get("preview"):
            ask("PUT", "api/preview", shots[i // 2 % 3], ticket)
        if asked is not None and d.get("take_photo", asked) > asked:
            ask("PUT", "api/photo?caption=" + urllib.parse.quote(instance), picture(n, 1920, 1080, "png"), ticket)
        if d.get("ai") and i % 5 == 0:
            ask("POST", "/ai/look", shots[0], ticket)
        asked, i = d.get("take_photo", asked), i + 1
        time.sleep(2)


def main():
    root = tempfile.mkdtemp(prefix="fake_cameras_")
    with open(os.path.join(root, "site.conf"), "w") as f:
        f.write(f"host = camera.example.org\npage_port = {PORT}\nrtsp_port = 18555\napi_port = {PORT + 1}\nschedule = cam/1 Eastern 75 6\nai_from = 2020-01-01 00:00\n")
    make_keys.main([], os.path.join(root, "cameras.json"))
    with open(os.path.join(root, "cameras.json")) as f:
        keys = json.load(f)
    for name, text in (("KEY.txt", keys["director"]), ("publish_key", "SECRETNAME"), ("ai_key", pretend_api.KEY), ("ai_ledger.json", '{"spent": {}}')):
        make_keys.write_text(os.path.join(root, name), text)
    api = pretend_api.Pretend()                      # AI on the host: a pretend service on this PC, nothing goes out
    print("folder:", root, flush=True)
    pretend_mediamtx.Pretend(PORT + 1, keys["api"])
    run = os.path.join(root, "run")
    os.makedirs(run)
    server = subprocess.Popen([sys.executable, "-c", "import functools, sys; sys.path[:0] = [sys.argv.pop(1), sys.argv.pop(1)]; port = int(sys.argv.pop(1)); import ai_host, cameras, pretend_server; pretend_server.install(); "
                               "ai_host.Host = functools.partial(ai_host.Host, api=('127.0.0.1', port), tls=False); cameras.main()",
                               TOP, HERE, str(api.server_address[1]), "--run", run, "--config", os.path.join(root, "site.conf")])
    time.sleep(1.5)
    for room in ROOMS:
        threading.Thread(target=camera, args=(room[0], keys["cameras"][room[0] - 1]["key"], *room[1:]), daemon=True).start()
    try:
        director = "Director " + keys["director"]
        for i in range(GUESTS + 6):
            name, place, note = PEOPLE[i]
            key = secrets.token_hex(32)
            _, d = ask("POST", "join", {"key_sha256": hashlib.sha256(key.encode()).hexdigest(), "name": name, "place": place, "note": note, "program": "1.0.0-beta.2"}, ip=f"192.0.2.{i}")
            if i < GUESTS:
                ask("POST", "api/request", {"code": d["code"], "accept": True, "tag": "concert" if "oncert" in place or i % 4 == 0 else "party"}, director)
                code, d = ask("GET", "join/" + d["code"], auth="Guest " + key, ip=f"192.0.2.{i}")
                if i % 5 != 4:
                    threading.Thread(target=camera, args=(d["n"], key, place, name, -20 - i, 30 if i % 3 != 2 else 0), daemon=True).start()
        since = {}
        while server.poll() is None:                 # a pretend radio-screen: opens a camera after 3 s, has room for three
            with open(os.path.join(run, "live.json"), encoding="utf-8") as f:
                d = json.load(f)
            wall = [w["feed"] for w in d.get("wall") or [d] if w.get("feed")]
            since = {w: since.get(w, time.time()) for w in wall}
            state = {w: "left_out" if i > 2 else "live" if time.time() - since[w] > 3 else "starting" for i, w in enumerate(wall)}
            with open(os.path.join(run, "status.json"), "w") as f:
                json.dump({"window": "Live" if wall else "Scenery", "wall_max": 3, "can": ["shut"], "lead": 5.7,
                           "wall": [{"feed": w, "state": state[w]} for w in wall] + [{"feed": w, "state": "shut"} for w in d.get("shut", [])]}, f)
            time.sleep(1)
    finally:
        server.terminate()


if __name__ == "__main__":
    main()
