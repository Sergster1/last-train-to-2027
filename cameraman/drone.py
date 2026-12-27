"""Tells the owner's avatar where the camera is, so its camera drone can fly there and show LIVE.
Does nothing on an avatar without these parameters, so it only ever works for the owner of that avatar."""
import glob, math, os, time
import osc
from vrcam import direction, wrap

P = "CamDrone/"
BEHIND = 0.35                                               # metres behind the lens: seen by people, never by the camera


def has_drone():
    """The avatar worn last knows the camera drone (VRChat writes a file with every avatar's parameters)."""
    files = glob.glob(os.path.expanduser("~/AppData/LocalLow/VRChat/VRChat/OSC/usr_*/Avatars/avtr_*.json"))
    try: return bool(files) and P + "Out" in open(max(files, key=os.path.getmtime), encoding="utf-8-sig").read()
    except OSError: return False


def local(pose, feet, yaw):
    """Camera pose in the world -> the drone's five values, each -1..1."""
    p = [pose[i] - direction(pose[3], pose[4])[i] * BEHIND - feet[i] for i in range(3)]; a = math.radians(yaw)
    x, y, z = p[0] * math.cos(a) - p[2] * math.sin(a), p[1], p[0] * math.sin(a) + p[2] * math.cos(a)
    cut = lambda v: round(min(1.0, max(-1.0, v)), 4)
    return {"X": cut(x / 20), "Y": cut((y - 4) / 8), "Z": cut(z / 20), "Yaw": cut(wrap(pose[4] - yaw) / 180), "Pitch": cut(wrap(pose[3]) / 90)}


class Drone:
    def __init__(self, send=None):
        self.send = send or (lambda k, v: osc.tx.sendto(osc.pack("/avatar/parameters/" + P + k, v), ("127.0.0.1", 9000)))
        self.on, self.flip, self.beat, self.t, self.tb, self.feet, self.yaw = has_drone(), False, False, 0, 0, None, 0

    def base(self, feet, yaw):
        """A new shot: the avatar marks its own place now, everything after this counts from there."""
        if not self.on: return
        self.feet, self.yaw, self.flip = [float(v) for v in feet], float(yaw), not self.flip; self.send("Set", self.flip)

    def follow(self, pose, live):
        """Call often; sends five times per second at most."""
        now = time.time()
        if not self.on or self.feet is None or now - self.t < .2: return
        self.t = now
        for k, v in local(pose, self.feet, self.yaw).items(): self.send(k, float(v))
        self.send("Live", bool(live)); self.send("Out", True)
        if now - self.tb > 2: self.tb, self.beat = now, not self.beat; self.send("Beat", self.beat)

    def tracked(self, aim):
        """Where the avatar says the picked spot or person is, in the world. None without those values."""
        if not self.on or self.feet is None or any(aim.get(k) is None for k in ("TrackX", "TrackY", "TrackZ")): return None
        a = math.radians(self.yaw); x, y, z = aim["TrackX"] * 20, aim["TrackY"] * 8 + 4, aim["TrackZ"] * 20
        return [self.feet[0] + x * math.cos(a) + z * math.sin(a), self.feet[1] + y, self.feet[2] - x * math.sin(a) + z * math.cos(a)]

    def home(self):
        if self.on: self.send("Live", False); self.send("Out", False)
