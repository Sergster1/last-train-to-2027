"""One private little world for a test: a fake server, a fake VRChat and the program, on ports, names and folders of their own. Several can run at once.
Needs a release build and ffmpeg. PLATCAM_BIN: folder of the two programs, PLATCAM_WORK: folder for everything written, FFMPEG: the ffmpeg.exe to use.
The window opens outside the screen, the clipboard is left alone, and only what was started here is stopped."""
import ctypes, ctypes.wintypes as w, json, os, re, shutil, socket, subprocess, sys, time, urllib.request
TOP = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
sys.path.insert(0, os.path.join(TOP, "tools"))
import fake_log                                                          # noqa: E402
X = os.environ.get("PLATCAM_BIN") or os.path.join(os.environ.get("CARGO_TARGET_DIR") or os.path.join(TOP, "target"), "release")
WORK = os.environ.get("PLATCAM_WORK") or os.path.join(TOP, "target", "stage")
FF = os.environ.get("FFMPEG") or shutil.which("ffmpeg")
TICKET = ("--test-ticket", "3-TESTKEYTESTKEYTESTKEY234")
class Stage:
    def __init__(self, name, slot=0, app=(), fake=None, log="hidden", server=None, ffmpeg=FF, grab_port=False, mock=True, exe=None, keep=False, settings=None, env=None):
        self.env = env or {}
        self.name, self.d, self.started = name, os.path.join(WORK, name), []
        self.http, rtsp, self.osc = 18990 + slot * 200, 18654 + slot * 200, 19000 + slot * 10
        if not keep: shutil.rmtree(self.d, True)
        os.makedirs(self.d, exist_ok=True)
        self.logs = os.path.join(self.d, "log"); os.makedirs(self.logs, exist_ok=True)
        if settings:
            os.makedirs(os.path.join(self.d, "app"), exist_ok=True)
            with open(os.path.join(self.d, "app", "settings.json"), "w") as f: json.dump(settings, f)
        if mock:
            with socket.socket() as q:
                if q.connect_ex(("127.0.0.1", self.http)) == 0: raise RuntimeError(f"something from an earlier test still answers on port {self.http}")
            self.start(sys.executable, "-I", os.path.join(TOP, "tools", "mock_server.py"), self.http, rtsp, os.path.join(self.d, "out"))
            for _ in range(50):
                try: socket.create_connection(("127.0.0.1", self.http), .2).close(); break
                except OSError: time.sleep(.1)
        if grab_port: self.sock = socket.socket(socket.AF_INET, socket.SOCK_DGRAM); self.sock.bind(("127.0.0.1", self.osc + 1))
        game, sender = f"fake_vrchat_{slot}.exe", f"FAKE-stage-{slot}"
        self.vr = None
        if fake is not None:
            copy = os.path.join(WORK, game)
            try: shutil.copy2(os.path.join(X, "fake_vrchat.exe"), copy)
            except PermissionError: pass                                 # still the same one
            f = [a.replace("ROOMLOG", os.path.join(self.logs, "output_log_2026-12-29_00-00-00.txt")) for a in fake]
            self.vr = self.start(copy, "--no-window", "--mute", "--osc-in", self.osc, "--osc-out", self.osc + 1, "--sender", sender, "--log", os.path.join(self.d, "osc.log"), "--image", os.path.join(TOP, "tools", "scene.png"), *f); time.sleep(1)
        self.world = None
        if log and not (fake and "--rooms" in fake): self.world = fake_log.Log(self.logs); self.world.enter("48213", log)
        self.cmd = [exe or os.path.join(X, "PlatformCamera.exe"), "--vrchat-exe", game, "--osc-out", self.osc, "--osc-in", self.osc + 1, "--sender", sender, "--server", server or f"http://127.0.0.1:{self.http}",
            "--ffmpeg", ffmpeg, "--appdata", os.path.join(self.d, "app"), "--pipe", "stage-" + name, "--test-hide", "--test-log", self.logs, *app]
        self.app, self.t0 = self.start(*self.cmd), time.time()
    def start(self, *cmd):
        p = subprocess.Popen([str(c) for c in cmd], stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, creationflags=0x08004000, env={**os.environ, "FFMPEG": FF, **self.env})
        ctypes.windll.kernel32.SetProcessAffinityMask(w.HANDLE(int(p._handle)), ctypes.c_size_t(0xFFFF0000)); self.started.append(p); return p
    def ctl(self, q): urllib.request.urlopen(f"http://127.0.0.1:{self.http}/ctl?{q}", timeout=5).read()
    def at(self, seconds): time.sleep(max(0, self.t0 + seconds - time.time())); return self
    def read(self, *path):
        try:
            with open(os.path.join(self.d, *path), encoding="utf-8", errors="replace") as f: return f.read()
        except OSError: return ""
    def said(self): return self.read("app", "log.txt")
    def server(self): return self.read("out", "server.log")
    def sent(self):
        """(second, address, rest) of every message to VRChat."""
        return [(float(a), b, c) for a, b, c in re.findall(r"^([\d.]+) (/\S+) ?(.*)$", self.read("osc.log"), re.M)]
    def stop(self, wait=0):
        try: self.app.wait(wait)
        except subprocess.TimeoutExpired: pass
        for p in self.started:
            if p.poll() is None: p.kill(); p.wait()
        if hasattr(self, "sock"): self.sock.close()
