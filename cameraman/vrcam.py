"""The VRChat camera as an object: knows its pose, moves smoothly, looks through OBS's Spout source."""
import base64, io, math, os, socket, threading, time
import osc, obs
from PIL import Image
POSE_FILE = os.path.join(os.path.dirname(os.path.abspath(__file__)), "last_pose.txt")
def wrap(a): return (a + 180) % 360 - 180
class Cam:
    def __init__(self, source="Spout2 Capture"):
        self.state, self.t, self.playing, self.changed = {}, {}, False, False; self.aim, self.shot = {}, None
        self.rx = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
        self.rx.setsockopt(socket.SOL_SOCKET, socket.SO_RCVBUF, 1 << 21)
        self.rx.bind(("127.0.0.1", 9001))
        threading.Thread(target=self._read, daemon=True).start()
        self.obs, self.source = obs.Obs(), source
        if os.path.exists(POSE_FILE): self.state["Pose"] = eval(open(POSE_FILE).read(), {"__builtins__": {}})
    def _read(self):
        while True:
            m = self.rx.recv(8192)
            if m.startswith(b"/dolly/Play\0"): self.playing = osc.unpack(m)[1][0]; continue
            if m.startswith(b"/avatar/change"): self.changed = time.time(); continue
            if m.startswith((b"/avatar/parameters/Launcher/", b"/avatar/parameters/Ray_", b"/avatar/parameters/CamDrone/")):     # the owner's launcher: a shot sends the camera to whoever it hit
                try: a, v = osc.unpack(m)
                except Exception: continue
                k = a.rsplit("/", 1)[1]
                if k in ("Shot", "Pick") and v[0] and v[0] != self.aim.get(k): self.shot = time.time()
                self.aim[k] = v[0]; continue
            if not m.startswith(b"/usercamera/"): continue
            try: a, v = osc.unpack(m)
            except Exception: continue
            self.state[a[12:]] = v if a.endswith("Pose") else v[0]; self.t[a[12:]] = time.time()
    @property
    def pose(self): return list(self.state["Pose"])
    def save(self): open(POSE_FILE, "w").write(repr(self.pose))
    def set(self, name, *v): osc.send(name, *v)
    def put(self, p): osc.send("Pose", *map(float, p))
    def goto(self, x=None, y=None, z=None, pitch=None, yaw=None, zoom=None, secs=2.0):
        a = self.pose; b = [a[i] if v is None else v for i, v in enumerate((x, y, z, pitch, yaw))]
        z0 = self.state.get("Zoom", 45.0); t0 = time.time()
        dp, dy = wrap(b[3] - a[3]), wrap(b[4] - a[4])
        while True:
            u = min(1, (time.time() - t0) / max(secs, .01)); e = u * u * u * (u * (6 * u - 15) + 10)
            self.put([a[i] + (b[i] - a[i]) * e for i in range(3)] + [a[3] + dp * e, (a[4] + dy * e) % 360, 0])
            if zoom is not None: osc.send("Zoom", float(z0 + (zoom - z0) * e))
            if u >= 1: break
            time.sleep(1 / 30)
    def see(self, w=640):
        d = self.obs.ask("GetSourceScreenshot", sourceName=self.source, imageFormat="jpg", imageWidth=w, imageHeight=w * 9 // 16)
        return Image.open(io.BytesIO(base64.b64decode(d["imageData"].split(",")[1]))).convert("RGB")
def sheet(ims, cols=3):
    w, h = ims[0].size; s = Image.new("RGB", (w * cols, h * ((len(ims) + cols - 1) // cols)))
    for i, im in enumerate(ims): s.paste(im, (i % cols * w, i // cols * h))
    return s
import numpy as np
def direction(pitch, yaw):
    p, y = math.radians(pitch), math.radians(yaw)
    return np.array([math.sin(y) * math.cos(p), -math.sin(p), math.cos(y) * math.cos(p)])
def aim(frm, to):
    d = np.subtract(to, frm); return math.degrees(-math.atan2(d[1], math.hypot(d[0], d[2]))), math.degrees(math.atan2(d[0], d[2])) % 360
def find_me(cam, spread=1.5, wait=1.2):
    """Where the local player is: VRChat aims the camera at them from three places, the rays cross there."""
    x, y, z = cam.pose[:3]; A, b, rays = np.zeros((3, 3)), np.zeros(3), []
    for dx, dz in ((0, 0), (spread, 0), (0, spread)):
        cam.set("LookAtMe", False); cam.goto(x + dx, y, z + dz, secs=.3); cam.set("LookAtMe", True); time.sleep(wait)
        p = cam.pose; o, d = np.array(p[:3]), direction(p[3], p[4]); M = np.eye(3) - np.outer(d, d)
        A += M; b += M @ o; rays.append((o, d))
    cam.set("LookAtMe", False); me = np.linalg.solve(A, b)
    miss = max(np.linalg.norm(np.cross(me - o, d)) for o, d in rays)
    return me, miss
