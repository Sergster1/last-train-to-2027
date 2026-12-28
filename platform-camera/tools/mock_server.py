"""Stand-in for the server, tests only: the HTTP API, and an RTSP door that demands a login before ffmpeg records.
   python -I mock_server.py HTTP_PORT RTSP_PORT OUTDIR [basic|digest]       needs ffmpeg on the PATH or in FFMPEG
   control: GET /ctl?tally=live&message=hi&photo=1&code=403   join=accept|refuse|remove|closed|busy   in=SECONDS to midnight   preview=0
            ai=1 the host's AI is offered   look=403|429|503 its next answers   count=0 an older server that counts no passengers
            slow=SECONDS the video door takes so long to say yes   stall=1 it takes nothing more"""
import sys, os, json, time, threading, subprocess, socket, hashlib, base64
from http.server import ThreadingHTTPServer, BaseHTTPRequestHandler
from urllib.parse import urlparse, parse_qs
HTTP, RTSP, OUT = int(sys.argv[1]), int(sys.argv[2]), sys.argv[3]
MODE = sys.argv[4] if len(sys.argv) > 4 else "digest"
FF = os.environ.get("FFMPEG", "ffmpeg")
KEYS = {3: "TESTKEYTESTKEYTESTKEY234"}      # number -> key; somebody who joined gets 7
ASK = {}                                    # code -> {"sha", "state", "name", "message"}
os.makedirs(OUT, exist_ok=True)
S = dict(tally="ready", message="", photo=0, code=0, midnight="Eastern", at=time.time() + 754, rtsp=1, stall=0, slow=0, preview=1, join="", ai=0, look=0, count=1)
RADIO = lambda: {"passengers": {"key": "0123456789abcdef", "host": "radio.example.org"}} if S["count"] else {}
log = open(os.path.join(OUT, "server.log"), "a", buffering=1)
def say(*a): print(f"{time.time():.2f}", *a, file=log)
def keep(what, body):                        # every single picture that ever came
    os.makedirs(os.path.join(OUT, "all"), exist_ok=True)
    open(os.path.join(OUT, "all", f"{what}-{time.time_ns()}.jpg"), "wb").write(body)
class H(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    def log_message(self, *a): pass
    def answer(self, code, v=None):
        b = json.dumps(v or {}).encode()
        self.send_response(code); self.send_header("Content-Length", str(len(b))); self.end_headers(); self.wfile.write(b)
    def go(self):
        u = urlparse(self.path); q = {k: v[0] for k, v in parse_qs(u.query).items()}
        body = self.rfile.read(int(self.headers.get("Content-Length") or 0))
        if u.path == "/ctl":
            for k, v in q.items(): S[k] = int(v) if v.lstrip("-").isdigit() else v
            if "in" in q: S["at"] = time.time() + float(q["in"])
            for a in ASK.values():
                if S["join"] == "accept" and a["state"] == "waiting": a["state"] = "accepted"
                if S["join"] == "refuse" and a["state"] == "waiting": a["state"], a["message"] = "refused", "Not this year, sorry."
                if S["join"] == "remove" and a["state"] == "accepted": a["state"], a["message"] = "gone", "The director removed this camera."; KEYS.pop(7, None)
            return self.answer(200, S)
        if u.path.startswith("/cam/join"): return self.join(u.path[10:], body)
        n = next((n for n, k in KEYS.items() if self.headers.get("Authorization") == f"Ticket {n}-{k}"), 0)
        if not n: say("401", u.path); return self.answer(401)
        if S["code"]: return self.answer(S["code"])
        p = u.path.rsplit("/", 1)[1]
        if u.path == "/ai/look":
            keep("look", body)
            say("look", len(body), body[:3].hex(), self.headers.get("Content-Type")); S["looks"] = S.get("looks", 0) + 1
            if not S["ai"]: return self.answer(403, {"error": "The host has not switched this on.", "state": "off"})
            if S["look"]: return self.answer(S["look"], {"error": "The limit for today is reached.", "state": "spent", "wait": 12})
            shot = ("sweep", "faces", "back")[S["looks"] % 3]
            return self.answer(200, {"blocked": False, "aim": "ok", "shot": shot, "direction": "right" if shot == "sweep" else "none", "zoom": "same"})
        if p == "hello":
            say("hello", body.decode())
            return self.answer(200, {"n": n, "rtsp": f"rtsp://127.0.0.1:{RTSP}/cam/{n}", "user": f"cam{n}", "video": {"w": 1280, "h": 720, "fps": 30, "kbps": 3000}, **RADIO()})
        if p == "beat":
            say("beat", body.decode())
            return self.answer(200, {"tally": S["tally"], "message": S["message"], "midnight": {"name": S["midnight"], "in": S["at"] - time.time()}, "take_photo": S["photo"], "preview": bool(S["preview"]), "ai": bool(S["ai"]), **RADIO()})
        if p in ("preview", "photo"):
            open(os.path.join(OUT, f"{p}.jpg"), "wb").write(body); keep(p, body); say(p, len(body), q)
            return self.answer(200)
        self.answer(404)
    def join(self, code, body):
        sha = lambda k: hashlib.sha256(k.encode()).hexdigest()
        if self.command == "POST":
            q = json.loads(body); say("join", body.decode())
            if S["join"] == "closed": return self.answer(403)
            if S["join"] == "busy": return self.answer(429)
            if len(q["key_sha256"]) != 64 or not 1 <= len(q["name"]) <= 24 or len(q["place"]) > 40: return self.answer(400, {"error": "name"})
            old = next((c for c, a in ASK.items() if a["sha"] == q["key_sha256"]), None)
            if old and ASK[old]["state"] in ("refused", "gone"): return self.answer(409)
            code = old or f"NEON-OWL-{42 + len(ASK)}"
            ASK.setdefault(code, {"sha": q["key_sha256"], "state": "waiting", "message": ""})
            return self.answer(200, {"state": "waiting", "code": code, "poll": 10, "expires_in": 172800})
        key = (self.headers.get("Authorization") or "").removeprefix("Guest "); a = ASK.get(code)
        if not a or a["sha"] != sha(key): return self.answer(404, {"state": "gone", "message": "There is no such request."})
        if self.command == "DELETE": a["state"], a["message"] = "gone", "You withdrew or left."; KEYS.pop(7, None)
        say(self.command, "join", code, a["state"])
        if a["state"] == "accepted": KEYS[7] = key
        self.answer(200, {"state": a["state"], "message": a["message"], "n": 7})
    do_GET = do_POST = do_PUT = do_DELETE = go
def ok(head):
    a = next((l.split(":", 1)[1].strip() for l in head.split("\r\n") if l.lower().startswith("authorization:")), "")
    method, uri = head.split()[:2]
    n = int(uri.split("/cam/")[1].split("/")[0]); KEY = KEYS.get(n)
    if not KEY: return False
    if MODE == "basic": return a == "Basic " + base64.b64encode(f"cam{n}:{KEY}".encode()).decode()
    m = lambda s: hashlib.md5(s.encode()).hexdigest()
    return f'response="{m(m(f"cam{n}:mock:{KEY}") + ":abc123:" + m(method + ":" + uri))}"' in a
def msg(c, buf):
    while b"\r\n\r\n" not in buf[0]:
        d = c.recv(4096)
        if not d: return None
        buf[0] += d
    h, r = buf[0].split(b"\r\n\r\n", 1); n = 0
    for l in h.decode().split("\r\n"):
        if l.lower().startswith("content-length:"): n = int(l.split(":")[1])
    while len(r) < n: r += c.recv(4096)
    buf[0] = r[n:]
    return h.decode(), r[:n]
def pump(a, b):
    try:
        while d := a.recv(65536):
            while S["stall"]: time.sleep(.2)
            b.sendall(d)
    except OSError: pass
    for s in (a, b):
        try: s.shutdown(2)
        except OSError: pass
count = 0
def door(c):
    global count
    ff = None
    try:
        buf = [b""]
        while True:
            m = msg(c, buf)
            if not m: return
            h, b = m
            if not ok(h):
                seq = next(l for l in h.split("\r\n") if l.lower().startswith("cseq"))
                say("rtsp 401 for", h.split("\r\n")[0])
                way = 'Basic realm="mock"' if MODE == "basic" else 'Digest realm="mock", nonce="abc123"'
                c.sendall(f"RTSP/1.0 401 Unauthorized\r\n{seq}\r\nWWW-Authenticate: {way}\r\n\r\n".encode()); continue
            break
        cam = h.split()[1].split("/cam/")[1].split("/")[0]; count += 1; n = count; port = RTSP + 100 + n
        f = os.path.join(OUT, f"rec{n}.mkv")
        ff = subprocess.Popen([FF, "-hide_banner", "-loglevel", "warning", "-y", "-rtsp_flags", "listen", "-i", f"rtsp://127.0.0.1:{port}/cam/{cam}", "-c", "copy", f], stdin=subprocess.DEVNULL, stderr=open(os.path.join(OUT, f"rec{n}.log"), "w"), creationflags=0x08000000)
        say("rtsp login ok, recording", f)
        time.sleep(S["slow"])
        for _ in range(50):
            time.sleep(.1)
            try: s = socket.create_connection(("127.0.0.1", port), 1); break
            except OSError: pass
        s.settimeout(None)
        s.sendall(h.encode() + b"\r\n\r\n" + b + buf[0])
        threading.Thread(target=pump, args=(s, c), daemon=True).start()
        pump(c, s); say("rtsp ended", n)
        try: ff.wait(8)
        except Exception: ff.kill()
    except Exception as e: say("door", repr(e))
    finally: c.close()
def doors():
    l = None
    while True:
        if S["rtsp"] and not l:
            l = socket.socket(); l.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1); l.bind(("127.0.0.1", RTSP)); l.listen(5); l.settimeout(.3)
        if not S["rtsp"] and l: l.close(); l = None
        if not l: time.sleep(.2); continue
        try: c, _ = l.accept()
        except OSError: continue
        c.settimeout(None); threading.Thread(target=door, args=(c,), daemon=True).start()
threading.Thread(target=doors, daemon=True).start()
ThreadingHTTPServer(("127.0.0.1", HTTP), H).serve_forever()
