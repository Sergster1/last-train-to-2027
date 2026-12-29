"""A slow start is no fault, and a line that gets stuck in the middle is still found at once. On this PC, with the real ffmpeg and a real receiver.
   python -B start_test.py WORKFOLDER [FOLDER_OF_THE_PROGRAM]          needs target/release and ffmpeg; about 90 s
The video door says yes at once, after 5 s and after 9 s: the program may not report anything, and picture and sound have to arrive. After that the door
takes nothing more: the program has to say so. Prints how long that took, to compare two versions. Stops only what it started.
Nobody hears it with FAKE_DEVICE set to a sound output without loudspeakers, see fake_vrchat.rs."""
import ctypes, ctypes.wintypes as w, glob, json, os, re, shutil, subprocess, sys, time, urllib.request
TOP = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
sys.path.insert(0, os.path.join(TOP, "tools"))
import fake_log                                                          # noqa: E402
WORK, X = os.path.abspath(sys.argv[1]), os.path.abspath((sys.argv[2:] or [os.path.join(TOP, "target", "release")])[0])
FF, HP, RP, started = os.environ.get("FFMPEG") or shutil.which("ffmpeg"), 18950, 18614, []
def start(*cmd):
    p = subprocess.Popen([str(c) for c in cmd], stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, creationflags=0x08004000, env={**os.environ, "FFMPEG": FF})
    ctypes.windll.kernel32.SetProcessAffinityMask(w.HANDLE(int(p._handle)), ctypes.c_size_t(0xFFFF0000)); started.append(p); return p
def ctl(q): urllib.request.urlopen(f"http://127.0.0.1:{HP}/ctl?{q}").read()
def run(slow):
    d = os.path.join(WORK, f"slow{slow}"); shutil.rmtree(d, True); os.makedirs(d)
    mock = start(sys.executable, "-I", os.path.join(TOP, "tools", "mock_server.py"), HP, RP, os.path.join(d, "out")); time.sleep(1.5); ctl(f"slow={slow}")
    game = start(os.path.join(X, "fake_vrchat.exe"), "--image", os.path.join(TOP, "tools", "scene.png")); time.sleep(1)
    fake_log.Log(os.path.join(d, "log")).enter("100")
    app = start(os.path.join(X, "PlatformCamera.exe"), "--vrchat-exe", "fake_vrchat.exe", "--osc-out", 19000, "--osc-in", 19001, "--sender", "FAKE-PlatformCamera-Test", "--server", f"http://127.0.0.1:{HP}",
        "--ffmpeg", FF, "--appdata", os.path.join(d, "app"), "--pipe", "start-test", "--test-hide", "--test-log", os.path.join(d, "log"), "--test-ticket", "3-TESTKEYTESTKEYTESTKEY234", "--test-instance", "Bar",
        "--test-consent", "--test-do", "0.1:sound,4:start", "--test-exit-after", 60)
    def said(what, since=0):
        try:
            with open(os.path.join(d, "app", "log.txt"), encoding="utf-8") as f: return what in f.read()[since:]
        except OSError: return False
    def until(what, s, since=0):
        t = time.time()
        while time.time() - t < s:
            if said(what, since): return time.time() - t
            time.sleep(.02)
    until("sending starts", 20); up = until("the server takes our picture", 40); time.sleep(8)
    early = said("sending stopped"); ctl("stall=1"); stuck = until("sending stopped", 25)
    with open(os.path.join(d, "app", "log.txt"), encoding="utf-8") as f: why = re.findall(r"sending stopped: (.*); again", f.read())
    for p in (app, game): p.kill(); p.wait()
    ctl("stall=0"); time.sleep(2); mock.kill(); mock.wait()
    recs = glob.glob(os.path.join(d, "out", "rec*.mkv"))
    if not recs: print(json.dumps({"door says yes after": slow, "picture taken after": up, "nothing arrived": why})); return False
    rec = max(recs, key=os.path.getsize)
    probe = json.loads(subprocess.run([FF.replace("ffmpeg.exe", "ffprobe.exe").replace("ffmpeg.EXE", "ffprobe.exe"), "-v", "error", "-count_packets", "-show_entries", "stream=codec_type,nb_read_packets", "-of", "json", rec], stdout=subprocess.PIPE, creationflags=0x4000).stdout)
    r = {"door says yes after": slow, "picture taken after": up and round(up, 1), "fault at the start": early, "stall found after": stuck and round(stuck, 1), "words": why[:1], **{s["codec_type"]: int(s["nb_read_packets"]) for s in probe["streams"]}}
    print(json.dumps(r), flush=True)
    # 8 s of 30 pictures and 47 pieces of sound, less what is lost when a recording is cut.
    return bool(up and not early and stuck and stuck < 12 and "slow or stuck" in str(why[:1]) and r["video"] > 200 and r["audio"] > 300)
try: good = [run(s) for s in (0, 5, 9)]
finally:
    for p in started:
        if p.poll() is None: p.kill()
print("ALL GOOD" if all(good) else f"WRONG: {good}"); sys.exit(not all(good))
