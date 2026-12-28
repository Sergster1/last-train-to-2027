"""What cameras.py asks of MediaMTX (the program that receives the video), always on this same server:

Door   tells MediaMTX which keys may publish now, through its control API, without a restart. Also cuts streams of
       people who were removed and of those who send far too much.
Eyes   looks at single key frames of the cameras, slowly: all of them for the director's page while that is open, and always those
       the director has approved, to notice black and frozen pictures.

MediaMTX forgets users added this way when it restarts, so Door compares and repairs every few seconds.
The names used here are from MediaMTX 1.23.0 (internal/api/api.go, internal/defs/api_internal_user.go, api_rtsp.go).
"""
import base64
import datetime
import http.client
import json
import os
import re
import shutil
import subprocess
import threading
import time
import urllib.parse

CAMERAS = "~^cam/([1-9]|1[0-9]|20)$"                  # the cameras' place in the config, see mediamtx_config.py
EVERY = 5              # seconds between two looks at MediaMTX when nothing changed
TOO_MUCH = 12_000      # kbit/s; the camera program sends 3000
MEASURE = 10           # seconds over which that is measured
EYES = 2               # how many cameras are looked at at the same time (mostly waiting for a key frame)
GREY = 64 * 36         # bytes: the same picture as small grey dots, for that
EYES_CPU = 0.2         # of one processor core, all of them together


def camera_number(name, prefix):
    m = re.fullmatch(prefix + r"([1-9]\d?)", name or "", re.A)
    return int(m[1]) if m else None


def when(text):
    """MediaMTX writes nanoseconds, which Python 3.10 cannot read."""
    text = re.sub(r"\.(\d{1,6})\d*", lambda m: "." + m[1].ljust(6, "0"), text).replace("Z", "+00:00")
    return datetime.datetime.fromisoformat(text).timestamp()


class Door:
    def __init__(self, desk, port, password, log):
        self.desk, self.port, self.log = desk, port, log
        self.login = "Basic " + base64.b64encode(b"desk:" + password.encode()).decode()
        self.since = {}                              # camera number -> when its key was last taken away or given
        self.given = {}                              # camera number -> the key's hash as we gave it. MediaMTX shows only "<redacted>"
        self.no_clocks = False                       # it has been said once that this MediaMTX cannot do it
        self.meters = {}                             # session id -> (time, bytes)

    def ask(self, method, path, body=None):
        c = http.client.HTTPConnection("127.0.0.1", self.port, timeout=4)
        try:
            c.request(method, "/v3/" + path, None if body is None else json.dumps(body),
                      {"Authorization": self.login, "Content-Type": "application/json"})
            r = c.getresponse()
            data = r.read(8 << 20)
            if r.status == 404 and method != "GET":  # already gone
                return {}
            if r.status != 200:
                raise OSError(f"MediaMTX answered {r.status}")
            return json.loads(data)
        except (http.client.HTTPException, ValueError) as e:
            raise OSError(type(e).__name__) from None
        finally:
            c.close()

    def everything(self, path):
        items, page, pages = [], 0, 1
        while page < pages:
            d = self.ask("GET", f"{path}?itemsPerPage=500&page={page}")
            items, page, pages = items + d["items"], page + 1, min(d["pageCount"], 20)
        return items

    def clocks(self):
        """Sound and picture belong together as the sender says, not as they arrive. MediaMTX forgets this when it starts again, and a change cuts
        the running cameras once, so only if it is not so yet. An older config without these paths, or a refusal, must not stop the rest."""
        path = urllib.parse.quote(CAMERAS, safe="")
        try:
            if self.ask("GET", "config/paths/get/" + path).get("useAbsoluteTimestamp") is False:
                self.ask("PATCH", "config/paths/patch/" + path, {"useAbsoluteTimestamp": True})
                self.log("video server: sound and picture now go by the sender's clock")
        except OSError as e:
            if "answered" not in str(e):             # it does not run at all: the caller says so
                raise
            if not self.no_clocks:
                self.log(f"video server: sound may be up to 0.2 s off its picture ({e})")
            self.no_clocks = True

    def sync(self):
        """Makes MediaMTX accept exactly the keys the desk accepts, then removes who should not be there."""
        self.clocks()                                # before anybody is let in
        want, known = self.desk.may_publish(), set()
        for u in self.everything("config/internal-users/list"):
            n = camera_number(u["user"], "cam")
            if n is None:
                continue
            may = [(p["action"], p.get("path")) for p in u["permissions"]]
            if n in known or n not in want or want[n] != self.given.get(n) or may != [("publish", f"cam/{n}")]:
                self.given.pop(n, None)              # also after our own restart: replaced once, a stream that runs is cut once
                self.ask("DELETE", "config/internal-users/delete/" + u["id"])
                self.since[n] = time.time()
            else:
                known.add(n)
        for n in want.keys() - known:
            self.since[n] = time.time()
            self.ask("POST", "config/internal-users/add", {"user": f"cam{n}", "pass": want[n], "ips": [],
                                                           "permissions": [{"action": "publish", "path": f"cam/{n}"}]})
            self.given[n] = want[n]
        now, meters = time.monotonic(), {}
        for s in self.everything("rtsp/sessions/list"):
            n = camera_number(s["user"], "cam") or (s["state"] == "publish" and camera_number(s["path"], "cam/"))
            if not n or s["state"] == "read":        # a viewer, or this server's own look at a camera
                continue
            if n not in want or when(s["created"]) < self.since.get(n, 0):
                self.ask("POST", "rtsp/sessions/kick/" + s["id"])
                self.log(f"Camera {n}: a running stream was cut")
                continue
            at, had = meters[s["id"]] = self.meters.get(s["id"], (now, s["inboundBytes"]))
            if now - at >= MEASURE:
                rate = (s["inboundBytes"] - had) * 8 / 1000 / (now - at)
                meters[s["id"]] = (now, s["inboundBytes"])
                if rate > TOO_MUCH:
                    self.desk.too_much(n, rate)
        self.meters = meters

    def run(self):
        while True:
            self.desk.changed.wait(EVERY)
            self.desk.changed.clear()
            try:
                self.sync()
                self.desk.video_answers(True)
            except (OSError, KeyError, TypeError, ValueError) as e:
                self.desk.video_answers(False)
                self.log(f"video server: {type(e).__name__} {e}" if self.desk.video_news else None)
                time.sleep(1)


class Eyes:
    """A preview sent by a guest could show something else than the guest's video, so the server looks for itself."""

    def __init__(self, desk, port, log):
        self.desk, self.port, self.log, self.limit = desk, port, log, None

    def command(self, n):
        if self.limit is None:                       # ffmpeg 4.4 calls it stimeout; its "timeout" means "listen"
            told = subprocess.run(["ffmpeg", "-hide_banner", "-h", "demuxer=rtsp"], stdin=subprocess.DEVNULL,
                                  stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, timeout=20).stdout
            self.limit = "-stimeout" if b"-stimeout" in told else "-timeout"
        nice = ["nice", "-n", "19"] if os.name == "posix" and shutil.which("nice") else []
        return nice + ["ffmpeg", "-hide_banner", "-nostdin", "-loglevel", "quiet", "-threads", "1", "-max_pixels",
                       str(1920 * 1088), "-skip_frame", "nokey", "-rtsp_transport", "tcp", "-allowed_media_types",
                       "video", self.limit, "4000000", "-probesize", "1000000", "-analyzeduration", "0", "-i",
                       f"rtsp://127.0.0.1:{self.port}/cam/{n}", "-filter_complex_threads", "1", "-filter_complex",
                       "[0:v:0]scale=320:180:force_original_aspect_ratio=decrease:flags=fast_bilinear,pad=320:180:-1:-1,split[a][b];"
                       "[b]scale=64:36:flags=area,format=gray[c]",
                       "-map", "[a]", "-frames:v", "1", "-c:v", "mjpeg", "-q:v", "5", "-pix_fmt", "yuvj420p", "-f", "image2pipe", "pipe:1",
                       "-map", "[c]", "-frames:v", "1", "-f", "rawvideo", "pipe:2"]          # nothing else is written there at "quiet"

    def look(self, n):
        """(JPEG, grey dots)"""
        try:
            done = subprocess.run(self.command(n), stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.PIPE, timeout=9)
            return done.stdout, done.stderr
        except (OSError, subprocess.SubprocessError):
            return b"", b""

    @staticmethod
    def spent():
        """Processor seconds of all finished child processes, or None where that is unknown (Windows)."""
        try:
            import resource
        except ImportError:
            return None
        used = resource.getrusage(resource.RUSAGE_CHILDREN)
        return used.ru_utime + used.ru_stime

    def run(self):
        while True:
            camera = self.desk.look_at()
            if not camera:
                time.sleep(0.5)
                continue
            start, before = time.monotonic(), self.spent()
            try:
                self.desk.seen(camera, *self.look(camera.n))
            except Exception as e:                   # one odd picture must not end the looking
                self.log(f"preview failed: {type(e).__name__}")
            cpu = 0.1 if before is None else self.spent() - before
            if before is not None:                   # the desk looks less often where a look costs much. On the high side: the other one's is in it
                self.desk.look_cost += (cpu - self.desk.look_cost) * (0.2 if self.desk.look_cost else 1)
            time.sleep(max(0.05, cpu / (EYES_CPU / EYES) - (time.monotonic() - start)))    # never above the budget


def start(desk, port, api_port, password, log):
    door, eyes = Door(desk, api_port, password, lambda text: text and log(text)), Eyes(desk, port, log)
    for work in [door.run] + [eyes.run] * EYES:
        threading.Thread(target=work, daemon=True).start()
