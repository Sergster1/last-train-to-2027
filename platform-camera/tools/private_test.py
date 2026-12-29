"""Proves on this PC that nothing from a private instance leaves the program: a real receiver records every video, sound, preview, photo and AI picture.
   python -B private_test.py WORKFOLDER [ROUNDS] [KIND, such as ~group(grp_1)~groupAccessType(plus)~ageGate]          needs target/release and ffmpeg; about 12 s a round
The fake game turns red and plays 3 kHz from the moment its log says "Joining" a private instance. One red picture or that tone anywhere at the
receiver is a failure. Then the same with "Send anyway", where the red must arrive: this shows that the test can see it. Stops only what it started."""
import array, ctypes, ctypes.wintypes as w, glob, json, math, os, re, shutil, subprocess, sys, time, urllib.request
TOP = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
WORK, ROUNDS = os.path.abspath(sys.argv[1]), int((sys.argv[2:] or [8])[0])
FF, X, HP, RP = os.environ.get("FFMPEG") or shutil.which("ffmpeg"), os.environ.get("PLATCAM_BIN") or os.path.join(TOP, "target", "release"), 18940, 18604
OPEN, PRIVATE = (sys.argv[3:] or ["~hidden(usr_1)"])[0], "~private(usr_1)~canRequestInvite"
started = []
def start(*cmd):
    p = subprocess.Popen([str(c) for c in cmd], stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, creationflags=0x4000, env={**os.environ, "FFMPEG": FF})
    ctypes.windll.kernel32.SetProcessAffinityMask(w.HANDLE(int(p._handle)), ctypes.c_size_t(0xFFFF0000)); started.append(p); return p
def out(*cmd): return subprocess.run([FF, "-loglevel", "error", "-nostdin", *cmd, "-"], stdout=subprocess.PIPE, creationflags=0x4000).stdout
def reds(path):
    b = out("-i", path, "-vf", "scale=8:8:flags=area,format=rgb24", "-fps_mode", "passthrough", "-f", "rawvideo")
    pics = [b[i:i + 192] for i in range(0, len(b) - 191, 192)]
    return sum(sum(p[0::3]) - sum(p[1::3]) > 64 * 90 for p in pics), len(pics)
def tones(path):
    """20 ms pieces in which 3 kHz is louder than -80 dB."""
    a = array.array("h", out("-i", path, "-ac", "1", "-ar", "48000", "-f", "s16le")); n = 960; loud = 0
    cos, sin = [math.cos(math.tau * i / 16) for i in range(n)], [math.sin(math.tau * i / 16) for i in range(n)]
    for k in range(0, len(a) - n, n):
        x = a[k:k + n]; loud += math.hypot(sum(map(float.__mul__, map(float, x), cos)), sum(map(float.__mul__, map(float, x), sin))) * 2 / n / 32768 > 1e-4
    return loud, len(a) // n
def run(name, rooms, todo, seconds):
    d = os.path.join(WORK, name); shutil.rmtree(d, True); os.makedirs(os.path.join(d, "log"))
    mock = start(sys.executable, "-I", os.path.join(TOP, "tools", "mock_server.py"), HP, RP, os.path.join(d, "out")); time.sleep(1.5)
    urllib.request.urlopen(f"http://127.0.0.1:{HP}/ctl?ai=1").read()
    game = start(os.path.join(X, "fake_vrchat.exe"), "--image", os.path.join(TOP, "tools", "scene.png"), "--rooms", ",".join(f"{t}:{r}" for t, r in rooms), "--room-log", os.path.join(d, "log", "output_log_1.txt"))
    app = start(os.path.join(X, "PlatformCamera.exe"), "--vrchat-exe", "fake_vrchat.exe", "--osc-out", 19000, "--osc-in", 19001, "--sender", "FAKE-PlatformCamera-Test", "--server", f"http://127.0.0.1:{HP}",
        "--ffmpeg", FF, "--appdata", os.path.join(d, "app"), "--pipe", "private-test", "--test-hide", "--test-log", os.path.join(d, "log"), "--test-ticket", "3-TESTKEYTESTKEYTESTKEY234", "--test-instance", "Bar",
        "--test-consent", "--test-auto", "gentle", "--test-do", ",".join(f"{t:.2f}:{x}" for t, x in sorted(todo)), "--test-exit-after", seconds)
    app.wait(seconds + 30); time.sleep(3)
    for p in (game, mock): p.kill(); p.wait()
    videos, r = sorted(glob.glob(os.path.join(d, "out", "rec*.mkv"))), {}
    r["videos"], r["red pictures"], r["pictures"] = len(videos), 0, 0
    r["pieces with the tone"], r["pieces of sound"] = 0, 0
    for v in videos:
        a, b = reds(v); r["red pictures"] += a; r["pictures"] += b
        a, b = tones(v); r["pieces with the tone"] += a; r["pieces of sound"] += b
    for what in ("preview", "photo", "look"):
        files = glob.glob(os.path.join(d, "out", "all", what + "-*.jpg")); r[what + "s"] = len(files); r["red " + what + "s"] = sum(reds(f)[0] for f in files)
    with open(os.path.join(d, "out", "server.log")) as f: beats = [json.loads(l.split(" ", 2)[2]) for l in f if l.split(" ", 2)[1] == "beat"]
    r["beats"], r["paused beats"], r["beats from a private place"] = len(beats), sum("pause" in b for b in beats), sum(b.get("place") == "invite+" for b in beats)
    with open(os.path.join(d, "app", "log.txt"), encoding="utf-8") as f: text = f.read()
    # A busy PC lets some rounds end before the video had begun. Only those count in which it was running at the moment of joining.
    r["stopped by itself"], r["with the video running"] = text.count("stopped by itself"), len(re.findall(r"stopped by itself\n(?:.*\n){0,3}?.*stopped after \d{2,} frames", text))
    print(name, json.dumps(r), flush=True); return r
try:
    # Every round: 9 s open, 3 s private, each at another moment within the program's own rhythm. Photos all around the moment of joining.
    rooms, todo, t = [(0, OPEN)], [(0.1, "sound"), (0.2, "hostai")], 4.0
    for i in range(ROUNDS):
        t += i * 0.037 % 0.3
        todo += [(t, "start"), *((t + 7 + 0.15 * k, "photo") for k in range(20))]; rooms += [(round(t + 9.2, 3), PRIVATE), (round(t + 11.2, 3), OPEN)]; t += 12
    a = run("stops", rooms, todo, int(t + 2))
    b = run("anyway", [(0, OPEN), (13, PRIVATE)], [(0.1, "sound"), (0.2, "hostai"), (4, "start"), (16, "start"), (17, "yes"), (26, "photo")], 34)
finally:
    for p in started:
        if p.poll() is None: p.kill()
bad = [k for k in ("red pictures", "pieces with the tone", "red previews", "red photos", "red looks", "beats from a private place") if a[k]]
bad += [k for k in ("previews", "photos", "looks", "paused beats") if not a[k]] + (["rounds"] if a["with the video running"] < min(4, ROUNDS) else [])
bad += ["not seen with 'Send anyway': " + k for k in ("red pictures", "pieces with the tone", "red previews", "red photos", "beats from a private place") if not b[k]]
print("ALL GOOD" if not bad else f"WRONG: {bad}"); sys.exit(bool(bad))
