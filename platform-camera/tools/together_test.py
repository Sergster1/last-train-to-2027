"""The real camera server next to an older program and this one, all on this PC.   python -B together_test.py SERVER_FOLDER OLD_PROGRAM.exe
SERVER_FOLDER: a copy of camera-server, with its tests and a stops.json. Both programs ask to join, are let in, send, get messages and orders; about 80 s."""
import base64, http.client, json, os, re, shutil, socket, subprocess, sys, threading, time
from stage import FF, WORK, Stage
SERVER, OLD = map(os.path.abspath, sys.argv[1:3]); sys.path[:0] = [SERVER, os.path.join(SERVER, "tests")]
import make_keys, pretend_mediamtx                                       # noqa: E401, E402
P, D, bad, began = 18960, os.path.join(WORK, "together_server"), [], []
def check(what, right, more=""): print("ok     " if right else "WRONG  ", what, "" if right else more, flush=True); right or bad.append(what)
shutil.rmtree(D, True); os.makedirs(os.path.join(D, "run"))
with open(os.path.join(D, "site.conf"), "w") as f: f.write(f"host = localhost\npage_port = {P}\nrtsp_port = {P + 1}\napi_port = {P + 2}\n")
make_keys.main([], os.path.join(D, "cameras.json")); KEY = json.load(open(os.path.join(D, "cameras.json"))); media = pretend_mediamtx.Pretend(P + 2, KEY["api"])
def door(c, n):
    """Takes a camera's line as the video server would: with its own name and key only."""
    def head(b=b""):
        while b"\r\n\r\n" not in b:
            d = c.recv(4096)
            if not d: raise OSError
            b += d
        h, r = b.split(b"\r\n\r\n", 1); size = int((re.findall(rb"(?i)content-length: *(\d+)", h) or [0])[0])
        while len(r) < size: r += c.recv(4096)
        return h.decode(), r[:size], r[size:]
    ff = sid = None
    try:
        rest = b""
        while not sid:
            h, body, rest = head(rest); a = re.search(r"(?i)authorization: basic (\S+)", h); path = re.search(r"/(cam/\d+)", h)[1]
            if a: user, _, pw = base64.b64decode(a[1]).decode().partition(":"); sid = media.publish(user, pw, path)
            if not sid: c.sendall(f"RTSP/1.0 401 Unauthorized\r\n{re.search(r'(?i)cseq: *[0-9]+', h)[0]}\r\nWWW-Authenticate: Basic realm=\"x\"\r\n\r\n".encode())
        port = P + 20 + n; ff = subprocess.Popen([FF, "-hide_banner", "-loglevel", "error", "-y", "-rtsp_flags", "listen", "-i", f"rtsp://127.0.0.1:{port}/{path}", "-c", "copy", os.path.join(D, f"{path[4:]}_{n}.mkv")], stdin=subprocess.DEVNULL, creationflags=0x08004000); began.append(ff)
        for _ in range(60):
            time.sleep(.1)
            try: s = socket.create_connection(("127.0.0.1", port), 1); break
            except OSError: pass
        s.settimeout(None); s.sendall(h.encode() + b"\r\n\r\n" + body + rest)
        def back():
            try:
                while d := s.recv(65536): c.sendall(d)
            except OSError: pass
        threading.Thread(target=back, daemon=True).start()
        while d := c.recv(65536):
            s.sendall(d)
            if sid in media.sessions: media.sessions[sid]["inboundBytes"] += len(d)
        s.close()
    except (OSError, TypeError): pass
    finally: media.sessions.pop(sid, None); c.close()
def doors():
    l = socket.socket(); l.bind(("127.0.0.1", P + 1)); l.listen(9); n = 0
    while True: c, _ = l.accept(); n += 1; threading.Thread(target=door, args=(c, n), daemon=True).start()
threading.Thread(target=doors, daemon=True).start()
def ask(what, body=None):
    c = http.client.HTTPConnection("127.0.0.1", P, timeout=8); c.request("POST" if body else "GET", "/cam/api/" + what, body and json.dumps(body), {"Authorization": "Director " + KEY["director"], "Content-Type": "application/json"})
    r = c.getresponse(); v = json.loads(r.read())
    if r.status != 200: raise RuntimeError(f"{what}: {r.status} {v}")
    return v
def until(f, secs=30):
    t = time.time()
    while time.time() - t < secs:
        if v := f(): return v
        time.sleep(.3)
def guest(name): return next((c for c in ask("state")["cameras"] if c.get("guest") and c["guest"]["name"] == name), None)
out = open(os.path.join(D, "server.txt"), "ab"); host = subprocess.Popen([sys.executable, "-B", os.path.join(SERVER, "cameras.py"), "--run", os.path.join(D, "run"), "--config", os.path.join(D, "site.conf")], stdin=subprocess.DEVNULL, stdout=out, stderr=out, creationflags=0x08004000); began.append(host)
time.sleep(2.5); stages = []
try:
    url = f"http://127.0.0.1:{P}"
    old = Stage("together_old", 1, app=("--test-instance", "Old Bar", "--test-consent", "--test-do", "2:join,34:start"), fake=["--query"], mock=False, server=url, exe=OLD); stages.append(old)
    new = Stage("together_new", 2, app=("--test-consent", "--test-do", "1:name,3:join,32:start"), fake=["--query", "--camera-closed", "--take-out-after", "2"], mock=False, server=url, exe=None); stages.append(new)
    r = until(lambda: (q := ask("state")["requests"]) and len(q) == 2 and {x["program"]: x for x in q})
    check("both ask to join, the new one with the name from the log", r and r["1.0.0-beta.4"]["place"] == "Test Bar #48213" and r["1.0.0-beta.3"]["place"] == "Old Bar", str(r))
    for x in r.values(): x["name"] and ask("request", {"code": x["code"], "accept": True})
    time.sleep(1); cams = [c for c in ask("state")["cameras"] if c.get("guest")]; check("both are let in", len(cams) == 2)
    n = {("old" if c["guest"]["place"] == "Old Bar" else "new"): c["n"] for c in cams}; cam = lambda w: next(c for c in ask("state")["cameras"] if c["n"] == n[w])
    check("the new one says it loudly", until(lambda: "told the person: The host let you in" in new.said(), 20))
    check("nothing is sent before START", not media.sessions and "sending starts" not in new.said() + old.said())
    for w in ("new", "old"): check(f"the {w} one sends after START, and the server counts its pictures", until(lambda: cam(w)["state"] == "sending" and cam(w)["fps"] > 28 and cam(w)["ready"], 40), str(cam(w)))
    print("       ", {w: {k: cam(w)[k] for k in ("n", "version", "instance", "state", "fps", "kbps")} for w in n})
    for w in n: ask("camera", {"n": n[w], "message": "/cam faces 1" if w == "new" else "Lovely crowd"})
    check("an order of the host reaches the camera", until(lambda: "the host orders: Shot(Some(Faces)" in new.said(), 8)); check("and is the next shot", until(lambda: "shot: all the faces" in new.said().split("host orders")[-1], 20))
    new.world.enter("777", "private"); check("a private instance: the server reads 'paused' and no name", until(lambda: cam("new")["paused"], 5) and cam("new")["instance"] == "Test Bar #48213", str(cam("new")))
    new.world.add("[Behaviour] OnLeftRoom"); new.world.enter("778"); check("back in an open one: the new name plate, and it waits for its person", until(lambda: cam("new")["instance"] == "Test Bar #778", 10) and cam("new")["state"] == "idle", str(cam("new")))
    out.flush(); text = open(os.path.join(D, "server.txt"), errors="replace").read() + "".join(open(os.path.join(D, "run", f), errors="replace").read() for f in os.listdir(os.path.join(D, "run")) if os.path.isfile(os.path.join(D, "run", f)))
    check("no id of an instance or a person anywhere at the server, no fault", not any(x in text for x in ("usr_", "wrld_", "~hidden", "Traceback", "fault (")), text[-500:])
finally:
    for s in stages: s.stop()
    for p in began:
        if p.poll() is None: p.kill()
print("ALL GOOD" if not bad else f"{len(bad)} WRONG: {bad}", flush=True); os._exit(bool(bad))
