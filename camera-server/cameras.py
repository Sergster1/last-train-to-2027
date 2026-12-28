#!/usr/bin/env python3
"""Platform Camera, server side: tickets, people who join, the director's desk, and what the radio screen shows.

    PlatformCamera.exe --HTTPS--> nginx /cam/ --> this (127.0.0.1:18770) --> run/live.json, live_gain, photos.jsonl, passengers.json
    director's browser --HTTPS--^                      |                       read by radio-screen
                                                       +--> MediaMTX: who may send video (video_server.py)

Standard library only. Runs as the normal user. Settings are in site.conf, the protocol is described in CAMERAS.md.
Rules it keeps: nothing goes on screen unless the director put it there, or a schedule the director switched on, or the automatic
director (autodirector.py), and that shows only cameras the director has looked at and approved. What it cannot vouch for goes off
air; keys are never logged; nothing a visitor sends becomes a file name.
"""
import argparse
import base64
import calendar
import collections
import hashlib
import hmac
import http.server
import ipaddress
import json
import math
import os
import re
import secrets
import shutil
import signal
import socket
import struct
import subprocess
import sys
import threading
import time
import unicodedata
import urllib.parse

import ai_host
import autodirector
import guests
import settings
import video_server

HERE = os.path.dirname(os.path.abspath(__file__))
CAMERAS = 20
VIDEO = {"w": 1280, "h": 720, "fps": 30, "kbps": 3000}

LOST_AFTER = 20        # seconds without a good picture before the live camera goes off air by itself
READY_WITHIN = 7       # a camera can be taken if it reported a good picture this recently (it reports every 2 s)
WALL = 4               # cameras on the party wall at most; what the screen can carry at the moment is in its status.json
WALL_LOST_AFTER = 120  # a lost camera stays on the wall's list this long: the screen closes its tile and opens it again by itself
GONE_AFTER = 10        # after this the page calls a camera disconnected
RESUME_WITHIN = 120    # after a longer pause than this, a restart comes up off air
KEEP_PHOTOS = 60
MAX_WAITING = 40       # photos waiting for the director, all cameras together
MAX_WAITING_EACH = 6

STILL = 4              # frozen: no part of the picture (64x36) has changed by more than this, of 255 ...
FROZEN = 45            # ... for so many seconds. The pictures are never exactly the same, also when what is filmed is
LOOK_SHARE = 0.025     # of one processor core for the looks at one camera, as measured on this machine
CAN = ()                                             # what a screen can do that has not said anything yet
ORDERS = ("board", "hide", "hold", "next", "away", "auto")           # the director's buttons for the automatic director

PAGE_OPEN = 15         # seconds after its last question that the director's page counts as open

ABOARD = 100           # people in one instance at most
FRESH = 15             # seconds: of several cameras in one instance the highest number that is not older counts
RIDE_GONE = 45         # an instance without news is dropped after this: a reconnect does not make the number jump
RIDE_COUNTS = 60       # an instance is counted among tonight's rides once a camera has been in it this long
NEEDS = (1, 0, 0, 2)   # the oldest camera program that may take part: 1.0.0-beta.2, the first that stops in private instances
PRIVATE = {"invite": "private", "invite+": "private", "unknown": "private", "unseen": "unseen"}       # what a program says -> what the page shows
PEAK_FROM = calendar.timegm((2026, 12, 31, 9, 0, 0))                 # the highest number starts anew here

JSON_LIMIT, JOIN_LIMIT, PREVIEW_LIMIT, PHOTO_LIMIT = 4096, 2048, 40 * 1024, 6 * 1024 * 1024
THREADS = 48
THREADS_EACH = 16      # for one address
CONNECTION_LIFE = 110  # seconds; nothing here takes longer

# What one ticket or address may do: (per second, burst)
RATES = {"beat": (1.5, 8), "hello": (0.3, 6), "preview": (0.6, 5), "photo": (1 / 30, 4), "look": (0.5, 6),
         "join": (1 / 6, 10), "poll": (0.25, 4), "address": (25, 100), "bad ticket": (1 / 10, 10), "bad director": (1 / 10, 10)}

HEADERS = {"X-Content-Type-Options": "nosniff", "Referrer-Policy": "no-referrer", "Cache-Control": "no-store",
           "X-Robots-Tag": "noindex, nofollow", "Cross-Origin-Resource-Policy": "same-origin",
           "Cross-Origin-Opener-Policy": "same-origin", "X-Frame-Options": "DENY"}


def log(msg):
    try:
        print(time.strftime("%Y-%m-%d %H:%M:%S"), msg, flush=True)
    except (OSError, ValueError):                    # disk full or odd terminal: never a reason to fail
        pass


class Refuse(Exception):
    """Answer the request with this HTTP code and a sentence that is safe to show."""

    def __init__(self, code, text):
        super().__init__(text)
        self.code, self.text = code, text


# ------------------------------------------------------------------ small tools

def clean(value, limit):
    """One plain line: no control, invisible or direction-changing characters, no towers of accents."""
    if not isinstance(value, str):
        return ""
    out, marks = [], 0
    for c in unicodedata.normalize("NFC", value[:limit * 8]):
        marks = marks + 1 if unicodedata.combining(c) else 0
        if marks <= 2:
            out.append(c if c.isprintable() else " ")
    return " ".join("".join(out).split())[:limit].rstrip()


def number(value, low, high, default=0.0):
    if isinstance(value, bool) or not isinstance(value, (int, float)):
        return default
    try:
        value = float(value)
    except OverflowError:
        return default
    return min(max(value, low), high) if math.isfinite(value) else default


def check_version(text):
    """Refuses a camera program that is too old. The very first one called itself plain "1.0.0", so without "-beta" is older than beta 1."""
    m = re.fullmatch(r"(\d{1,4})\.(\d{1,4})\.(\d{1,4})(?:-beta\.(\d{1,4}))?", text, re.A)
    if not m or (*map(int, m.groups()[:3]), int(m[4] or 0)) < NEEDS:
        raise Refuse(426, "Your Platform Camera is too old for this party. Please download the new version, then everything works as before")


def digest(text):
    return hashlib.sha256(text.encode("utf-8", "replace")).digest()


def image_size(data):
    """(kind, width, height) of a JPEG or PNG from its own header, without decoding. None if it is neither."""
    if data[:8] == b"\x89PNG\r\n\x1a\n" and data[12:16] == b"IHDR" and len(data) > 33:
        return ("png", *struct.unpack(">II", data[16:24]))
    if data[:3] != b"\xff\xd8\xff":
        return None
    at = 2
    while at + 9 < len(data):
        if data[at] != 0xFF:
            return None
        mark = data[at + 1]
        if mark == 0xFF:                             # padding
            at += 1
            continue
        if mark == 0x01 or 0xD0 <= mark <= 0xD8:     # markers without a length
            at += 2
            continue
        if 0xC0 <= mark <= 0xCF and mark not in (0xC4, 0xC8, 0xCC):
            height, width = struct.unpack(">HH", data[at + 5:at + 9])
            return "jpeg", width, height
        if mark in (0xD9, 0xDA):
            return None
        length = struct.unpack(">H", data[at + 2:at + 4])[0]
        if length < 2:
            return None
        at += 2 + length
    return None


converting = threading.Lock()                        # one picture at a time: the server is small


def to_png(data):
    """An untrusted JPEG or PNG, decoded and drawn again by ffmpeg as a fresh PNG of at most 1280x720."""
    size = image_size(data)
    if not size:
        raise Refuse(400, "That is not a JPEG or PNG picture")
    kind, w, h = size
    if not (64 <= w <= 8192 and 64 <= h <= 8192 and w * h <= 40_000_000):
        raise Refuse(400, "The picture is too large or too small")
    cmd = ["ffmpeg", "-hide_banner", "-loglevel", "error", "-protocol_whitelist", "pipe",
           "-threads", "1", "-max_pixels", "41000000", "-f", kind + "_pipe", "-i", "pipe:0",
           "-map", "0:v:0", "-frames:v", "1", "-map_metadata", "-1",
           "-vf", r"scale=w=min(1280\,iw):h=min(720\,ih):force_original_aspect_ratio=decrease,format=rgb24",
           "-threads", "1", "-c:v", "png", "-f", "image2pipe", "pipe:1"]
    if os.name == "posix":                           # last in the queue for the CPU, and no more than 900 MB
        cmd = ["nice", "-n", "15"] + (["prlimit", "--as=900000000"] if shutil.which("prlimit") else []) + cmd
    if not converting.acquire(timeout=20):
        raise Refuse(503, "Busy with other photos, try again")
    try:
        done = subprocess.run(cmd, input=data, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, timeout=15)
    except subprocess.TimeoutExpired:
        raise Refuse(400, "The picture took too long to read") from None
    except OSError:
        raise Refuse(500, "The server cannot convert pictures right now") from None
    finally:
        converting.release()
    new = image_size(done.stdout)
    if done.returncode or not new or new[0] != "png" or new[1] > 1280 or new[2] > 720:
        raise Refuse(400, "The picture could not be read")
    return done.stdout


class Buckets:
    """Rate limits: every (kind, who) may do `burst` things at once and `rate` per second after that."""

    def __init__(self, mono=time.monotonic):
        self.mono, self.lock, self.levels = mono, threading.Lock(), collections.OrderedDict()

    def allow(self, kind, who, cost=1.0):
        """Takes `cost` if there is room. cost=0 only asks."""
        rate, burst = RATES[kind]
        with self.lock:
            now = self.mono()
            level, at = self.levels.pop((kind, who), (burst, now))
            level = min(burst, level + (now - at) * rate)
            ok = level >= 1
            self.levels[kind, who] = (level - cost if ok else level, now)
            while len(self.levels) > 5000:           # forget whoever has been quiet longest
                self.levels.popitem(last=False)
            return ok


# -------------------------------------------------------------- the director's desk

class Camera:
    KEPT = ("enabled", "instance", "operator", "version", "caption", "message", "ask", "tag", "ai", "counts", "hidden")
    LATER = {"ai": False, "counts": True, "hidden": False}           # not in the files of older versions

    def __init__(self, n, label="", guest=None):
        self.n, self.feed, self.label = n, f"cam/{n}", label
        self.guest, self.tag = guest, "party"        # the request of somebody who joined; "party" or "concert"
        self.ai = False                              # may use the AI that the host pays for
        self.enabled, self.instance, self.operator, self.version = True, "", "", ""
        self.caption, self.message, self.ask = "", "", 0
        self.state, self.fps, self.kbps, self.audio_db, self.music = "idle", 0.0, 0, -90.0, False
        self.beat_at = self.good_at = self.preview_at = -1e9          # monotonic; "good" = picture is going out
        self.preview, self.preview_no = b"", 0
        self.checked = False                         # preview: our own look at the video, or only sent by the program
        self.look_at, self.look_wait, self.looking = -1e9, 0, False
        self.grey, self.still_since, self.look = b"", 0.0, None      # what our last look says about black and frozen, see `measure`
        self.hidden = False                          # the director pressed HIDE: no schedule brings it back either
        self.addresses = {}                          # who used this ticket lately, to notice a shared one
        self.sending_photo = False
        self.paused, self.private = False, ""        # its program has stopped it; "private" or "unseen" while it sends from such a place
        self.counts = True                           # its passengers are part of the sum; the director's choice
        self.has_key = False                         # was told this server's ride_key
        self.aboard, self.ride, self.aboard_at, self.ride_since = 0, "", -1e9, 0.0          # no ride: no number


class Desk:
    """Everything that is decided. One lock; every public method takes it. Clocks can be replaced in tests."""

    def __init__(self, run, keys, stops, clock=time.time, mono=time.monotonic, offset=0.0, data=None, schedule="", rtsp="", form="wall", scenes=()):
        self.scenes = scenes                             # when a scene that must not be covered is in the picture, see load_scenes
        self.run, self.stops, self.clock, self.mono, self.offset = run, stops, clock, mono, offset
        self.data, self.rtsp, self.first_entry = data or run, rtsp, schedule
        self.lock = threading.RLock()
        self.cameras = {n: Camera(n) for n in range(1, CAMERAS + 1)}
        self.fixed = {c["n"]: hashlib.sha256(c["key"].encode()).hexdigest() for c in keys["cameras"]}
        self.keys = dict(self.fixed)                 # camera number -> sha256 of the key that may use it now
        for c in keys["cameras"]:
            self.cameras[c["n"]].label = clean(c.get("label"), 40)
        self.book = guests.Book()
        self.changed = threading.Event()             # who may send video has changed: tell MediaMTX
        self.video_ok, self.video_news, self.looked_at = None, False, -1e9
        self.ai, self.ai_stopped = None, False       # ai_host.Host if there is a key
        # {"feed","caption","since","by": schedule id or None,"until","wall": [],"focus": None,"without": []}
        # With a party wall "wall" has 2 to 4 {"feed","caption","since"}, the main room first, and "feed" is the main room.
        # From the automatic director: "by" is "auto", and "raw" is what it wants in the file.
        self.live = None
        self.auto, self.orders, self.told = autodirector.fresh(), [], NOTHING_TOLD             # its memory, buttons, last answer
        self.wanted_form, self.faulty_until = form, -1e9
        self.shut = []                               # feeds whose doors the screen closes at once and keeps closed until they are on air again
        self.can = list(CAN)                         # what the radio's screen says it can do: "shut", "train". Without "shut" no camera of anybody may go on it
        self.status, self.file = (None, None), None  # status.json as last read; live.json as last written
        self.look_cost = 0.0                         # processor seconds of one look, as measured
        self.next = None                             # a feed or "wall"
        self.wall = []                               # the feeds chosen for the wall, in order. On air only after "take"
        self.gain = 0.0
        self.photos, self.shown = [], []             # waiting for a decision; already on their way to the screen
        self.last_id = 0
        self.events = collections.deque(maxlen=30)
        self.notes, self.source_bad_since = {}, {}  # what live_source.sh says about each feed
        self.saved_at = -1e9
        # Passengers. Programs scramble the name of their instance with this key, so that two in one instance count once
        # and nobody here learns which it is. Only in memory, a new one at every start; neither it nor a ride is ever logged.
        self.ride_key, self.host = secrets.token_hex(16), urllib.parse.urlsplit(rtsp).hostname or ""
        self.peak, self.rides_seen, self.counted_at, self.count_file = 0, set(), self.now(), ({}, self.mono() + FRESH + 8)
        self.schedule = self.prepared()
        for d in ("photos", "photos_waiting", "source"):
            os.makedirs(os.path.join(run, d), exist_ok=True)
        self.load()
        self.direct()

    def now(self):
        return self.clock() + self.offset

    def prepared(self):
        """The entry from site.conf, "cam/1 Eastern 75 6". Switched off until the owner switches it on."""
        m = re.fullmatch(r"(\S+) (.+) (-?\d+) (\d+)", self.first_entry)          # or "cam/1+cam/2 ..." for a wall
        stop = m and next((s for s in self.stops if s["name"] == m[2]), None)
        feeds = list(dict.fromkeys(m[1].split("+")))[:WALL] if m else []
        if not all(re.fullmatch(r"obs|cam/[1-9]\d?", f, re.A) for f in feeds):
            log("site.conf: the line `schedule` is not usable")
            return []
        return [{"id": 1, "feed": feeds[0], "more": feeds[1:], "stop": stop["name"], "at": stop["at"], "before": int(m[3]), "minutes": int(m[4]),
                 "caption": "", "on": False, "status": "waiting", "retry": 0}] if stop else []

    # ---- files

    def put(self, name, text, folder=None):
        """Atomic write: the screen may read at any moment."""
        path = os.path.join(folder or self.run, *name.split("/"))
        with open(path + ".tmp", "wb") as f:
            f.write(text if isinstance(text, bytes) else text.encode("utf-8"))
        os.replace(path + ".tmp", path)

    def content(self):
        """What live.json should say now."""
        out = dict(self.live.get("raw") or {k: self.live[k] for k in ("feed", "caption", "since")}) if self.live else {}
        if self.live and self.live["wall"]:
            if not self.by_auto():
                out["wall"] = [{k: e[k] for k in ("feed", "caption")} for e in self.live["wall"]]
            if self.live["focus"]:
                out["focus"] = self.live["focus"]
        if self.shut and "shut" in self.can:
            out["shut"] = list(self.shut)
        return out

    def put_live(self):
        on = self.feeds()
        self.shut = [f for f in self.shut if f not in on]
        out = self.content()
        try:
            self.put("live.json", json.dumps(out, ensure_ascii=False))
            self.file = out
        except OSError:
            self.file = None
            if self.live:
                raise
            try:                                     # disk full: a missing file also means "nothing on air"
                os.remove(os.path.join(self.run, "live.json"))
            except FileNotFoundError:
                pass

    def save(self):
        """What a restart needs. A failure here must never undo or stop a decision."""
        try:
            self.put("guests.json", json.dumps({
                "open": self.book.open, "ai_stopped": self.ai_stopped, "requests": self.book.entries,
                "cameras": {str(n): {k: getattr(self.cameras[n], k) for k in Camera.KEPT} for n in self.keys},
            }, ensure_ascii=False, indent=1), self.data)
            self.put("cameras_state.json", json.dumps({
                "alive": self.clock(), "live": self.live, "next": self.next, "wall": self.wall, "gain": self.gain,
                "last_id": self.last_id, "photos": self.photos, "schedule": self.schedule, "auto": self.auto, "shut": self.shut, "can": self.can,
            }, ensure_ascii=False, indent=1))
        except OSError as e:
            log(f"could not save the state: {e.strerror}")
        self.saved_at = self.mono()

    def load_guests(self):
        path = os.path.join(self.data, "guests.json")
        try:
            with open(path, encoding="utf-8") as f:
                old = json.load(f)
            kept = {int(n): {**{k: c[k] for k in Camera.KEPT if k not in Camera.LATER}, **{k: c.get(k, v) is True for k, v in Camera.LATER.items()}}
                    for n, c in old["cameras"].items()}
            self.book.load(old)
            self.ai_stopped = old.get("ai_stopped") is True
        except FileNotFoundError:
            return
        except Exception as e:                       # damaged: nobody who joined gets in, the owner's tickets do
            log(f"guests.json is not usable ({type(e).__name__}), starting without guests")
            self.book = guests.Book()
            return shutil.copyfile(path, path + ".bad")
        for r in self.book.entries:
            if r["state"] == "accepted":
                if r["n"] in self.keys or r["n"] not in self.cameras:        # the owner made a ticket for this number
                    self.book.end(r, "gone", "The owner needed this camera number. You can ask again", self.clock())
                    kept.pop(r["n"], None)
                else:
                    self.seat(r, r["n"])
        for n in kept.keys() & self.keys.keys():
            self.cameras[n].__dict__.update(kept[n])

    def load(self):
        self.load_guests()
        path = os.path.join(self.run, "cameras_state.json")
        try:
            with open(path, encoding="utf-8") as f:
                old = json.load(f)
            self.next, self.gain, self.last_id = old["next"], float(old["gain"]), int(old["last_id"])
            self.schedule = [{"more": [], **e} for e in old["schedule"]]
            self.wall = old.get("wall", [])
            self.photos = [p for p in old["photos"] if p["n"] in self.keys and os.path.exists(self.waiting(p))]
            for feed in {f"cam/{n}" for n in self.cameras.keys() - self.keys.keys()}:
                self.unplan(feed)
            self.can, self.shut = [x for x in old.get("can", CAN) if x in ("shut", "train")], [f for f in old.get("shut", []) if isinstance(f, str)]
            self.auto = old["auto"] if isinstance(old.get("auto"), dict) else self.auto
            for feed, r in self.auto["cams"].items():                    # the approved ones have some seconds to report, as those on air
                if r["board"] and not r["ill"] and self.camera_of(feed):
                    self.camera_of(feed).good_at = self.mono()
            live = old["live"] and {"wall": [], "focus": None, "without": [], **old["live"]}
            stay = [e for e in live["wall"] or [live] if e["feed"] == "obs" or self.camera_of(e["feed"])] if live else []
            if stay and 0 <= self.clock() - old["alive"] <= RESUME_WITHIN and (live["by"] != "auto" or len(stay) == len(live["wall"] or [live])):
                self.live = live if live["by"] == "auto" else self.with_feeds(live, stay)          # a short restart: carry on, the cameras have 20 s to report
                for camera in filter(None, map(self.camera_of, self.feeds())):
                    camera.good_at = self.mono()
                self.say(f"Server restarted, still on air: {self.on_air_name()}")
            else:
                for e in self.schedule:              # was open, may open again while its time lasts
                    if e["status"] == "open":
                        e["status"] = "waiting"
        except FileNotFoundError:
            pass
        except Exception as e:                       # damaged: start clean and off air, keep the file for a look
            log(f"state file not usable ({type(e).__name__}), starting fresh")
            self.live, self.next, self.wall, self.photos, self.schedule = None, None, [], [], self.prepared()
            self.auto, self.shut, self.can = autodirector.fresh(), [], []                      # nobody is approved
            shutil.copyfile(path, path + ".bad")
        try:
            with open(os.path.join(self.run, "photos.jsonl"), encoding="utf-8") as f:
                self.shown = [json.loads(line) for line in f if line.strip()][-KEEP_PHOTOS:]
            self.last_id = max([self.last_id] + [p["id"] for p in self.shown])
        except (OSError, ValueError, KeyError, TypeError):
            self.shown = []
        self.load_peak()
        known = {os.path.basename(self.waiting(p)) for p in self.photos}
        for name in os.listdir(os.path.join(self.run, "photos_waiting")):
            if name not in known:
                os.remove(os.path.join(self.run, "photos_waiting", name))
        self.put_live()
        self.put("live_gain", f"{self.gain:g}\n")
        self.save()

    def waiting(self, photo):
        return os.path.join(self.run, "photos_waiting", "%d.png" % photo["id"])

    # ---- words

    def new_id(self):                                # always rising, also across restarts
        self.last_id = max(self.last_id + 1, int(self.clock() * 1000))
        return self.last_id

    def say(self, text, alert=False):
        self.events.appendleft({"id": self.new_id(), "at": int(self.clock()), "text": text, "alert": alert})
        log(text)

    def alarm(self, text):
        with self.lock:
            self.say(text, alert=True)

    def camera_of(self, feed):
        """None also for a number that nobody has."""
        m = re.fullmatch(r"cam/([1-9]\d?)", feed, re.A) if isinstance(feed, str) else None
        return self.cameras[int(m[1])] if m and int(m[1]) in self.keys else None

    def known_feed(self, feed):
        if feed == "obs" or self.camera_of(feed):
            return feed
        raise Refuse(400, "Nobody has that camera" if isinstance(feed, str) else "There is no such camera")

    def name(self, feed):
        return "OBS" if feed == "obs" else "Camera " + feed.split("/")[1]

    # ---- what is on air: one camera or a wall

    def entries(self):
        return (self.live["wall"] or [self.live]) if self.live else []

    def feeds(self):
        return [e["feed"] for e in self.entries()]

    def on_air_name(self):
        names = [self.name(f) for f in self.feeds()]
        return names[0] if len(names) == 1 else "the wall with " + ", ".join(names)

    @staticmethod
    def with_feeds(live, entries):
        """The same broadcast with these cameras. The first is the main room; a single one is no wall."""
        entries = [{k: e[k] for k in ("feed", "caption", "since")} for e in entries]
        focus = live["focus"] if len(entries) > 1 and live["focus"] and live["focus"]["feed"] in [e["feed"] for e in entries] else None
        return {**live, **entries[0], "wall": entries if len(entries) > 1 else [], "focus": focus}

    def by_auto(self):
        return bool(self.live) and self.live["by"] == "auto"

    def air(self, live):
        """Changes what is on air, or nothing at all if the file cannot be written."""
        before, shut, self.live = self.live, self.shut, live
        try:
            self.put_live()
        except OSError:
            self.live, self.shut = before, shut
            raise
        self.source_bad_since = {f: t for f, t in self.source_bad_since.items() if f in self.feeds()}

    def ready(self, feed):
        camera = self.camera_of(feed)
        return feed == "obs" or bool(camera and camera.enabled and self.mono() - camera.good_at <= READY_WITHIN)

    # ---- the automatic director, see autodirector.py

    def board_id(self, n):
        """Who has this number now, for the approval. Not the hash of the key, that is nobody's business."""
        return digest("board" + self.keys[n]).hex()[:12]

    def approved(self, c):
        r = self.auto["cams"].get(c.feed)
        return bool(r and r["board"] and r["id"] == self.board_id(c.n))

    def form(self):
        return "train" if self.wanted_form == "train" and "train" in self.can else "wall"

    def direct(self):
        """One step: tells the automatic director how things are and does what it decides. Returns what it has to say. Called four
        times a second, and at once when a button is pressed or a camera has to go."""
        orders, self.orders, m, out = self.orders, [], self.mono(), None
        screen = self.screen() or {"wall": {}, "max": None, "lead": None, "age": 1e9}
        if m >= self.faulty_until:
            cams = {c.feed: {"id": self.board_id(c.n), "enabled": c.enabled, "paused": c.paused or "shut" not in self.can, "silent": m - c.good_at, "previewed": self.looked(c),
                             "caption": self.words(c.feed), "audio_db": c.audio_db, "music": c.music, "home": "", "look": c.look}
                    for c in (self.cameras[n] for n in sorted(self.keys))}
            seen = {"lead": screen["lead"], "max": screen["max"], "at": self.now() - screen["age"], "states": screen["wall"], "shut": "shut" in self.can,
                    "manual": bool(self.live) and not self.by_auto(), "print": False, "scene_until": screen.get("scene_until")}      # "print": the photograph is not built yet
            try:
                out = autodirector.step(self.now(), cams, seen, orders, self.auto, self.stops, self.form(), self.scenes)
            except Exception as e:                   # the screen goes dark and it starts again; who was approved stays approved
                tb = e.__traceback__
                while tb.tb_next:
                    tb = tb.tb_next
                self.faulty_until = m + 5
                self.say(f"The automatic director had a fault ({type(e).__name__}, line {tb.tb_lineno}). It starts again in a few seconds", alert=True)
        if out is None:
            self.auto, self.told = only_approvals(self.auto, {q.get("feed") for q in orders if q["do"] == "hide"}), NOTHING_TOLD
        else:
            self.auto, self.told = out["state"], out
            for feed in out["shut"]:
                self.bar(feed)
        before = self.feeds()
        if out is None or out["live"] is not None or not self.auto["auto"]:
            self.live = self.from_auto(out and out["live"]) if not self.live or self.by_auto() else self.live
        try:
            if self.content() != self.file:
                self.put_live()                      # first the screen, then everything that takes time
        except OSError:
            self.off("the disk is full", True)
        if self.feeds() != before:
            log("automatic: " + (", ".join(map(self.name, self.feeds())) or "nobody") + " on screen")
        for text in out["notes"] if out else ():
            self.say(text)
        if out is None or out["save"]:
            self.save()
        return out["notes"] if out else []

    def from_auto(self, raw):
        """Its decision in the form of `live`. The times of the screen's file are those of this server's clock, also in a rehearsal."""
        if not raw:
            return None
        raw = {**raw, "since": int(raw["since"] - self.offset), "form": self.form()}
        since = {e["feed"]: e["since"] for e in self.entries()}
        entries = [{"feed": e["feed"], "caption": e["caption"], "since": since.get(e["feed"], int(self.clock()))} for e in raw.get("wall") or [raw] if e["feed"]]
        live = self.with_feeds({"by": "auto", "until": None, "focus": self.live and self.live["focus"], "without": []}, entries)
        return {**live, "feed": raw["feed"], "caption": raw["caption"], "raw": raw}

    def bar(self, feed):
        """The screen closes the doors of this one at once and never opens them again before it is on air again."""
        if feed not in self.shut:
            self.shut = self.shut + [feed]

    def drop(self, feed, why="", hide=False):
        """This camera leaves the screen now, whoever has put it there. `hide`: it also needs a new approval."""
        self.bar(feed)
        if hide:
            self.orders.append({"do": "hide", "feed": feed})
        if not self.by_auto():
            self.off(why, feed=feed)
        self.direct()
        if feed in self.feeds():                     # cannot happen; if it does, rather nobody than this one
            self.off(why, True)

    def order(self, d):
        """A button for the automatic director. Returns what it answers."""
        with self.lock:
            do, on, n = d.get("do"), d.get("on"), d.get("n")
            c = self.cameras[n] if type(n) is int and n in self.keys else None
            if do not in ORDERS or do in ("board", "hold", "auto") and not isinstance(on, bool) or do in ("board", "hide") and not c:
                raise Refuse(400, "Bad request")
            if do == "hide" or do == "board" and not on:
                c.hidden = True
                self.not_next(c.feed)
                self.drop(c.feed, "hidden", hide=True)
                self.save()
                return []
            if do == "board":
                if d.get("id") != self.board_id(n):
                    raise Refuse(409, "Somebody else has this number now. Look again")
                if not c.enabled:
                    raise Refuse(409, f"Ticket {n} is switched off")
                if not self.looked(c):
                    raise Refuse(409, f"Look at camera {n} first: the server has no picture of it right now")
                c.hidden = False
            if do == "away" and not self.by_auto():
                self.off()
            self.orders.append({"do": do, "on": on, "feed": c and c.feed, "id": d.get("id")})
            notes = self.direct()
            self.save()
            return notes

    def off_air(self):
        """The big button: nothing on the screen, and the automatic does not bring anything back in the next moments."""
        with self.lock:
            if self.live and not self.by_auto() or not self.auto["auto"]:
                self.off()
            else:
                self.order({"do": "away"})

    def headline(self):
        """One line for the director: what is happening and why. Names are the captions."""
        s, t, form = self.auto, self.now() + self.auto["lead"], self.form()
        short = lambda f: clean(self.words(f), 24) or self.name(f)
        wait = lambda at: f"{max(0, math.ceil(at - t))} s" if at - t < 100 else f"{round((at - t) / 60)} min"
        count = lambda n, what: f"{n} {what}" + ("" if n == 1 else "s")
        cams, on = s["cams"], self.feeds()
        ticked = [f for f in cams if cams[f]["board"]]
        healthy = [f for f in ticked if not cams[f]["ill"]]
        if "shut" not in self.can:
            return ("The radio screen is too old to hide a camera at once" if self.screen() else "The radio screen has not said yet that it can hide a camera at once") + ", so no camera is shown."
        if not s["auto"]:
            return "AUTO is off. Cameras come on by hand only."
        if self.live and not self.by_auto():
            return f"You show {', '.join(map(short, on))} by hand. AUTO goes on {autodirector.AFTER_MANUAL} s after OFF AIR."
        if s["rest"] and s["rest"] - t <= autodirector.AFTER_MANUAL:
            return f"Cameras come back by themselves in {wait(s['rest'])}."
        if s["rest"]:
            return f"The train is away. It comes back by itself in {wait(s['rest'])}."
        coming = next((q for q in s["cues"] if q["do"] != "off"), None)
        names = ", ".join(map(short, coming["feeds"])) if coming else ""
        if on:
            head = f"Showing {len(on)} of {count(len(ticked), 'camera')}"
            if s["hold"]:
                return head + f". HOLD: they stay for another {wait(s['hold'])} at most."
            if any(-autodirector.LAST[form] < t - x["at"] < autodirector.FREEZE for x in self.stops):
                return head + ". Nothing changes until 20 s after midnight."
            if coming:
                return head + (f", next: {names} in {wait(coming['at'])}." if names else f", next change in {wait(coming['at'])}.")
            return head + (f". The doors close in {wait(s['cues'][0]['at'])}." if s["cues"] else ".")
        if not ticked:
            sending = sum(self.ready(f) for f in cams)
            return "Nobody is approved yet" + (f": {count(sending, 'camera')} {'is' if sending == 1 else 'are'} sending." if sending else ", and no camera is sending.")
        if not healthy:
            return "Nobody to show. " + ", ".join(f"{short(f)}: {cams[f]['ill']}" for f in ticked[:3]) + (f" and {len(ticked) - 3} more." if len(ticked) > 3 else ".")
        if names:
            return f"Next: {names} in {wait(coming['at'])}."
        plan = s["coming"]
        return f"Only the night train, on purpose. {count(len(healthy), 'camera')} ready" + (f", next in {wait(plan['start'])}" if plan and plan["start"] > t else "") + (
            f" for {plan['stop']}." if plan and plan["stop"] else ".")

    # ---- from the camera programs

    def hello(self, n, body):
        with self.lock:
            c = self.cameras[n]
            c.instance = guests.without_codes(clean(body.get("instance"), 40))
            if not c.guest:                          # somebody who joined keeps the name the owner accepted
                c.operator = clean(body.get("operator"), 24)
            c.version = clean(body.get("version"), 20)
            if self.mono() - c.beat_at > 30:
                self.say(f"Camera {n} connected: {c.label if c.guest else c.instance or 'no name'}")
            c.beat_at = self.mono()
            self.save()
            return {**self.seat_of(n), "passengers": self.count_with(c)}

    def seat_of(self, n):
        return {"n": n, "rtsp": f"{self.rtsp}/cam/{n}", "user": f"cam{n}", "video": VIDEO}

    def beat(self, n, body, address=""):
        with self.lock:
            c, m = self.cameras[n], self.mono()
            c.state = body.get("state") if body.get("state") in ("idle", "sending", "error") else "error"
            c.fps, c.kbps = number(body.get("fps"), 0, 240), int(number(body.get("kbps"), 0, 99999))
            c.audio_db, c.music = number(body.get("audio_db"), -90, 10, -90.0), body.get("music_warning") is True
            place, before = body.get("place"), (c.paused, c.private)
            c.paused = body.get("pause") is True
            if c.paused:
                c.state, c.fps, c.kbps = "idle", 0.0, 0
            c.private = PRIVATE.get(place, "") if isinstance(place, str) and c.state == "sending" else ""
            if c.paused and not before[0]:
                self.let_go(c)
            if c.private == "private" and before[1] != "private":
                self.say(f"Camera {n} sends from a private instance", alert=True)
            c.beat_at = m
            c.addresses = {a: t for a, t in {**c.addresses, address: m}.items() if m - t < 15}
            if c.state == "sending" and c.fps >= 1:
                c.good_at = m
            self.hear_aboard(c, body)
            auto = self.told["tally"].get(c.feed)
            tally = ("live" if c.feed in self.feeds() or auto == "live" else "next" if auto == "next" or self.next == c.feed or self.next == "wall" and c.feed in self.wall
                     else "ready" if self.ready(c.feed) else "off")
            stop = self.next_stop()
            return {"tally": tally, "message": c.message or self.auto["auto"] and self.told["messages"].get(c.feed) or "", "take_photo": c.ask, "preview": self.watched() and not self.looked(c),
                    "ai": bool(self.ai and c.guest and c.ai and c.enabled and not self.ai_stopped and self.ai.room(c.guest["key"])),
                    "passengers": self.count_with(c),
                    "midnight": stop and {"name": stop["name"], "in": max(0, math.ceil(stop["at"] - self.now()))}}

    def let_go(self, c):
        """Its program has paused the camera: off the screen at once, and no last picture is kept. When it is back, the automatic
        director or the schedule takes it again by itself; if it was on by hand, one press does."""
        c.good_at, c.preview, c.checked, c.grey, c.look = -1e9, b"", False, b"", None
        by = self.live["by"] if c.feed in self.feeds() else "auto"
        self.drop(c.feed, "paused by its program")
        if by == "auto":
            return self.save()
        if self.live:
            self.live["without"] = [f for f in self.live["without"] if f != c.feed]
        else:
            for e in self.schedule:
                if by is not None and e["id"] == by:
                    e["status"], e["retry"] = "waiting", 0
        if by is None:
            self.next = self.next or ("wall" if self.live and len(self.wall) > 1 else c.feed)
        self.save()

    # ---- passengers: everybody in the instances of the cameras, see "Passengers" in the protocol

    def count_with(self, c):
        c.has_key = True
        return {"key": self.ride_key, "host": self.host}

    def hear_aboard(self, c, body):
        """A missing number says nothing new, null or nonsense takes the last one back. One camera has one number, so nobody can add more than ABOARD."""
        if "aboard" not in body or not c.has_key:    # without our key: scrambled for the server before a restart, would count twice
            return
        aboard, ride = body["aboard"], body.get("ride")
        if type(aboard) is not int or not 0 <= aboard <= ABOARD or not isinstance(ride, str) or not re.fullmatch(r"[0-9a-f]{16}", ride, re.A):
            c.ride = ""
            return
        if ride != c.ride:
            c.ride_since = self.mono()
        c.aboard, c.ride, c.aboard_at = aboard, ride, self.mono()

    def rides(self):
        """ride -> people in it. The highest fresh number; if none is fresh, the last one there was."""
        heard = {}
        for c in (self.cameras[n] for n in self.keys):
            age = self.mono() - c.aboard_at
            if c.ride and c.counts and age < RIDE_GONE:
                heard.setdefault(c.ride, []).append((age, c.aboard))
        return {ride: max((n for age, n in all_ if age <= FRESH), default=min(all_)[1]) for ride, all_ in heard.items()}

    def load_peak(self):
        """The last passengers.json is also what a restart needs."""
        try:
            with open(os.path.join(self.run, "passengers.json"), encoding="utf-8") as f:
                old = json.loads(f.read(4096))
            self.peak, self.counted_at = int(number(old["peak"], 0, ABOARD * CAMERAS)), number(old["at"], 0, self.clock()) + self.offset
        except (OSError, ValueError, KeyError, TypeError, RecursionError):
            pass                                     # none yet, or not one of ours

    def count(self):
        """For the screen: passengers.json, every 2 s while something changes, else every 10 s. Not in the first seconds after a
        start, while the cameras come back: the screen goes on with the old file."""
        with self.lock:
            m, before, self.counted_at = self.mono(), self.counted_at, self.now()
            if before < PEAK_FROM <= self.counted_at:
                self.peak, self.rides_seen = 0, set()
            rides = self.rides()
            self.rides_seen |= {c.ride for c in self.cameras.values() if rides.get(c.ride) and c.counts and m - c.ride_since >= RIDE_COUNTS}
            out = {"aboard": sum(rides.values()), "instances": sum(n > 0 for n in rides.values())}
            self.peak = max(self.peak, out["aboard"])
            out.update(peak=self.peak, total_rides=len(self.rides_seen))
            last, due = self.count_file
            if m < due and (out == last or m < due - 8):
                return
            self.count_file = out, m + 10
            text = json.dumps({**out, "at": int(self.clock())})
        try:                                         # after the lock: nobody waits for the disk
            self.put("passengers.json", text)
        except OSError:                              # disk full: the file gets old and the screen shows nothing
            pass

    # ---- AI that the host pays for, see ai_host.py

    def ai_who(self, c):
        """Whose account in the ledger. Refuses everybody whom the owner has not switched on."""
        with self.lock:
            if self.ai_stopped:
                raise ai_host.No(403, "stopped", "The owner has stopped the host's AI for everybody")
            if not c.guest or not c.ai:
                raise ai_host.No(403, "off", "The owner has not switched on the host's AI for you")
            return c.guest["key"]

    def stop_ai(self, stop, why=""):
        with self.lock:
            if self.ai and stop != self.ai_stopped:
                self.ai_stopped = stop
                self.say(why or ("AI on the host was stopped for everybody" if stop else "AI on the host may be used again"), alert=bool(why))
                self.save()

    def preview(self, n, data):
        size = image_size(data)
        if not size or size[0] != "jpeg" or size[1] > 640 or size[2] > 360:
            raise Refuse(400, "A preview must be a small JPEG")
        with self.lock:
            c = self.cameras[n]
            if not self.looked(c) and not c.paused:  # our own look at the video is better than what a guest says it is
                c.preview, c.preview_at, c.preview_no, c.checked = data, self.mono(), c.preview_no + 1, False
        return {"ok": True}

    # ---- our own previews, made by video_server.Eyes

    def watched(self):
        return self.mono() - self.looked_at < PAGE_OPEN

    def looked(self, c):
        return c.checked and self.mono() - c.preview_at < 60

    def look_at(self):
        """The camera that has waited longest for a look, or None."""
        with self.lock:
            m, best, most = self.mono(), None, 1.0
            for n in self.keys:                      # with nobody at the page only the approved ones, for black and frozen pictures
                c = self.cameras[n]
                if not self.watched() and not self.approved(c):
                    continue
                every = c.look_wait or (5 if self.next == c.feed else 10 if c.feed in self.feeds() or c.feed in self.wall or self.told["tally"].get(c.feed) == "next"
                                        else 20 if self.watched() else 30)
                every = max(every, self.look_cost / LOOK_SHARE)
                if self.ready(c.feed) and not c.looking and (m - c.look_at) / every >= most:
                    best, most = c, (m - c.look_at) / every
            if best:
                best.looking, best.look_at = True, m
            return best

    def seen(self, c, data, grey=b""):
        size = image_size(data)
        with self.lock:
            c.looking = False
            if size == ("jpeg", 320, 180) and len(data) < 100_000 and c.enabled and not c.paused:
                c.preview, c.preview_at, c.preview_no, c.checked, c.look_wait = data, self.mono(), c.preview_no + 1, True, 0
                self.measure(c, grey)
            else:                                    # nothing to see: ask less and less often
                c.look_wait = min(120, max(10, c.look_wait * 2))

    def measure(self, c, grey):
        """Is it black, does it stand still? `grey`: the same picture in 64x36 grey dots. Dark with something bright in it is a party
        at night and not black. A new mark for every look, until nothing has moved for FROZEN seconds: then the mark stays."""
        if len(grey) != video_server.GREY:
            return
        if len(c.grey) != len(grey) or max(abs(a - b) for a, b in zip(c.grey, grey)) > STILL:
            c.grey, c.still_since = grey, self.mono()
        mark = hashlib.sha256(c.grey).hexdigest()[:12] + ("" if self.mono() - c.still_since >= FROZEN else f" {c.preview_no}")
        c.look = {"no": c.preview_no, "mean": max(sum(grey) / len(grey), max(grey) / 4), "hash": mark}

    def photo_room(self, n):
        """Called before the picture is received, so nobody can fill the disk or the queue."""
        with self.lock:
            if self.cameras[n].paused:
                raise Refuse(409, "Photos work while you are sending")
            if self.cameras[n].sending_photo:
                raise Refuse(429, "The last photo is still being sent")
            if len(self.photos) >= MAX_WAITING or sum(p["n"] == n for p in self.photos) >= MAX_WAITING_EACH:
                raise Refuse(429, "Enough photos are waiting for the director")
            self.cameras[n].sending_photo = True

    def photo(self, n, png, caption):
        with self.lock:
            _, w, h = image_size(png)
            p = {"id": self.new_id(), "n": n, "from": self.cameras[n].label or self.cameras[n].instance, "caption": clean(caption, 60), "at": int(self.clock()), "w": w, "h": h}
            self.put("photos_waiting/%d.png" % p["id"], png)
            self.photos.append(p)
            self.say(f"Camera {n} sent a photo")
            self.save()
        return {"ok": True}

    # ---- people who join

    def join(self, body, address):
        """A new request, or the same one again if this key has asked before."""
        with self.lock:
            now, key = self.clock(), body.get("key_sha256")
            if not isinstance(key, str) or not re.fullmatch(r"[0-9a-f]{64}", key, re.A):
                raise Refuse(400, "key_sha256 must be 64 characters 0-9a-f")
            self.book.tidy(now)
            r = next((r for r in self.book.entries if r["key"] == key), None)
            if r and r["state"] not in ("waiting", "accepted"):
                raise Refuse(409, "This key cannot ask again. Start over with a new key")
            if not r:
                if not self.book.open:
                    raise Refuse(403, "The owner takes no new requests at the moment")
                name, place, note = (guests.without_codes(clean(body.get(k), most)) for k, most in (("name", 24), ("place", 40), ("note", 80)))
                if not any(c.isalnum() for c in name):
                    raise Refuse(400, "name is missing")
                waiting = self.book.waiting()
                if sum(self.book.addresses.get(r["code"]) == address for r in waiting) >= guests.OPEN_EACH:
                    raise Refuse(429, "There are already 3 open requests from your address")
                if len(waiting) >= guests.OPEN_ALL:
                    raise Refuse(429, "Too many people are waiting for an answer. Try again later")
                r = {"code": guests.new_code({r["code"] for r in self.book.entries}), "key": key, "name": name, "place": place,
                     "note": note, "program": clean(body.get("program"), 20), "at": now, "state": "waiting", "n": None, "message": "", "ended": 0.0}
                self.book.entries.append(r)
                self.book.addresses[r["code"]] = address
                self.save()
            return {**self.request_state(r), "code": r["code"], "poll": 10}

    def request_state(self, r):
        if r["state"] == "waiting":
            return {"state": "waiting", "expires_in": max(0, int(r["at"] + guests.REQUEST_LIFE - self.clock()))}
        if r["state"] == "accepted":
            return {"state": "accepted", **self.seat_of(r["n"])}
        return {"state": r["state"], "message": r["message"]}

    def ask_request(self, code, key, leave=False):
        """For the guest's program. None if there is no such request or the key is not its key."""
        with self.lock:
            r = self.book.with_key(code, key)
            if r and leave and r["state"] == "waiting":
                self.book.end(r, "gone", "You have withdrawn this request", self.clock())
                self.save()
            elif r and leave and r["state"] == "accepted":
                self.vacate(r["n"], "You have left", "left")
            return r and self.request_state(r)

    def seat(self, r, n):
        r.update(state="accepted", n=n)
        self.keys[n] = r["key"]
        self.cameras[n] = Camera(n, r["name"], r)
        self.cameras[n].operator, self.cameras[n].version = r["name"], r["program"]
        self.changed.set()

    def answer_request(self, code, accept, tag="party"):
        with self.lock:
            r = self.book.find(code) if isinstance(code, str) else None
            if not r or r["state"] != "waiting":
                raise Refuse(409, "That request is no longer open")
            if accept:
                n = next((n for n in self.cameras if n not in self.keys), None)
                if n is None:
                    raise Refuse(409, f"All {CAMERAS} cameras are taken. Throw somebody out first")
                self.seat(r, n)
                self.cameras[n].tag = "concert" if tag == "concert" else "party"
                self.book.addresses.pop(code, None)
                self.say(f"Camera {n} is now {r['name']} ({code})")
            else:
                self.book.end(r, "refused", "The owner said no to this request", self.clock())
            self.save()

    def set_door(self, is_open, refuse_all):
        """Whether new requests are taken; in a flood also: no to everybody who waits."""
        with self.lock:
            if isinstance(is_open, bool):
                self.book.open = is_open
            for r in self.book.waiting() if refuse_all else ():
                self.book.end(r, "refused", "The owner has closed all open requests", self.clock())
            self.save()

    def throw_out(self, n):
        with self.lock:
            if type(n) is not int or n not in self.keys:
                raise Refuse(409, "Nobody has that camera number")
            if n in self.fixed:                      # a ticket the owner made: its key stays valid but switched off
                return self.set_camera(n, {"enabled": False})
            self.vacate(n, "The owner has removed this camera", "was removed")

    def vacate(self, n, message, how):
        """Takes the key away first, then everything that still points to this number: it may belong to somebody else soon."""
        c = self.cameras[n]
        del self.keys[n]
        self.changed.set()
        self.cameras[n] = Camera(n)
        self.book.end(c.guest, "gone", message, self.clock())
        self.drop(c.feed, f"{c.label} {how}")
        self.unplan(c.feed)
        for p in [p for p in self.photos if p["n"] == n]:
            self.photos.remove(p)
            try:
                os.remove(self.waiting(p))
            except OSError:
                pass                                 # swept up at the next start
        self.say(f"Camera {n}, {c.label}, {how}")
        self.save()

    def unplan(self, feed):
        self.not_next(feed)
        for e in self.schedule:
            if feed in e["more"] or feed == e["feed"] and e["more"]:         # a wall goes on with the others
                e["feed"], *e["more"] = [f for f in [e["feed"], *e["more"]] if f != feed]
                self.say(f"The wall for {e['stop']} goes on without camera {feed[4:]}, which is free now", alert=e["on"])
            elif e["feed"] == feed and e["on"]:
                e["on"] = False
                self.say(f"The schedule for {e['stop']} was switched off: camera {feed[4:]} is free now", alert=True)

    # ---- between here and MediaMTX, see video_server.Door

    def may_publish(self):
        with self.lock:
            return {n: "sha256:" + base64.b64encode(bytes.fromhex(k)).decode() for n, k in self.keys.items() if self.cameras[n].enabled}

    def video_answers(self, ok):
        with self.lock:
            self.video_news = ok != self.video_ok and not (ok and self.video_ok is None)
            self.video_ok = ok
            if self.video_news:
                self.say("The video server answers again" if ok else
                         "The video server does not answer: new cameras cannot send and nobody can be cut off", alert=not ok)

    def too_much(self, n, rate):
        with self.lock:
            if n in self.keys and self.cameras[n].enabled:
                self.set_camera(n, {"enabled": False})
                self.say(f"Camera {n} sent {rate / 1000:.0f} Mbit/s, far too much. It was switched off", alert=True)

    # ---- from the director

    def take(self, feed, caption=None, seen=False, by=None, until=None):
        """Puts a camera, or with "wall" the chosen wall, on air. `seen`: what the page showed as on air (all feeds with "+"
        between them), so two directors cannot fight unknowingly."""
        with self.lock:
            if seen is not False and seen != ("+".join(self.feeds()) or None):
                raise Refuse(409, "Someone else just changed what is on air. Look again")
            if feed == "wall":
                feeds = [f for f in self.wall if f in self.feeds() or not self.why_not(f)]
                if len(feeds) < 2:
                    raise Refuse(409, "A wall needs two cameras that are sending")
                left_out = [f for f in self.wall if f not in feeds]
                shown = {e["feed"]: e["caption"] for e in self.entries()}
                names = {}
                for c in filter(None, map(self.camera_of, feeds)):           # by hand also the room's own name of a ticket the owner made
                    names[c.feed] = shown.get(c.feed) or self.words(c.feed) or ("" if c.guest else c.instance)
                self.take_wall(feeds, {**names, **({"obs": caption} if caption else {})})
                self.unhide(feeds)
                self.wall = feeds
                if left_out:
                    self.say(", ".join(map(self.name, left_out)) + " is not on the wall: no picture", alert=True)
                return self.save()
            feed = self.known_feed(feed)
            before, on = self.live, self.feeds()
            why = self.why_not(feed)
            if why and (feed not in on or self.camera_of(feed) and not self.camera_of(feed).enabled):
                raise Refuse(409, why)
            if caption is None:                      # by schedule: only words the director or the owner wrote
                caption = next((e["caption"] for e in self.entries() if e["feed"] == feed), None) or self.words(feed)
            caption = clean(caption, 60)
            if by is None:
                self.unhide([feed])
            if on == [feed] and not self.by_auto():
                self.air({**before, "caption": caption, **({"by": by, "until": until} if by is not None else {})})
            else:                                    # from the wall back to one: this camera simply goes on
                since = next((e["since"] for e in self.entries() if e["feed"] == feed), int(self.clock()))
                self.air({"feed": feed, "caption": caption, "since": since, "by": by, "until": until, "wall": [], "focus": None, "without": []})
                self.say(f"On air: {self.name(feed)}" + (" (schedule)" if by is not None else ""))
            if self.next == feed:
                self.next = None
            self.save()

    def unhide(self, feeds):
        """Taken by hand: the director wants to see it after all. For the automatic it still needs a new approval."""
        for c in filter(None, map(self.camera_of, feeds)):
            c.hidden = False

    def due(self, feed):
        """The schedule may open it."""
        c = self.camera_of(feed)
        return self.ready(feed) and not (c and (c.hidden or "shut" not in self.can))

    def why_not(self, feed):
        """Why this feed cannot go on air now, or None."""
        camera = self.camera_of(feed)
        if camera and not camera.enabled:
            return f"Ticket {camera.n} is switched off"
        if camera and camera.paused:
            return f"{self.name(feed)} was paused by its program"
        if camera and "shut" not in self.can:
            return "The radio screen is too old, or not started yet: it could not hide a camera at once. Only OBS can go on it"
        if not self.ready(feed):
            return f"{self.name(feed)} is not sending a picture"
        if feed == "obs":                            # checked every few seconds while it is lined up
            self.read_notes()
            note = self.notes.get("obs")
            if note and note["state"] == "failed" and 0 <= self.clock() - note["at"] < 12:
                return note["reason"]
        return None

    def words(self, feed):
        """The caption if the director gives none: never something a guest can change later."""
        c = self.camera_of(feed)
        return c and (c.caption or c.guest and clean(c.guest["place"], 60) or c.label) or ""

    # ---- the party wall

    def take_wall(self, feeds, captions=None, by=None, until=None):
        """These feeds in this order, the main room first. Who is on air already goes on without a break."""
        old = {e["feed"]: e for e in self.entries()}
        entries = [{"feed": f, "since": old[f]["since"] if f in old else int(self.clock()),
                    "caption": clean((captions or {}).get(f) or (old[f]["caption"] if f in old else self.words(f)), 60)} for f in feeds]
        if feeds == self.feeds() and by is None and not self.by_auto():
            by, until = self.live["by"], self.live["until"]
        fresh = {"by": by, "until": until, "wall": [], "focus": self.live and self.live["focus"], "without": []}
        self.air(self.with_feeds(fresh, entries))
        self.say(f"On air: {self.on_air_name()}" + (" (schedule)" if by is not None else ""))
        if self.next == "wall" or self.next in feeds:
            self.next = None

    def set_wall(self, body):
        """Choosing: add, out, main or move one camera, or clear. Nothing of this is seen before "take"."""
        with self.lock:
            if body.get("clear") is True:
                self.wall = []
                self.next = None if self.next == "wall" else self.next
                return self.save()
            what = next((k for k in ("add", "out", "main", "move") if k in body), None)
            if not what:
                raise Refuse(400, "Bad request")
            feed = self.known_feed(body[what])
            if what == "add":
                if feed in self.wall:
                    return
                wall = self.wall or self.feeds()               # one more beside what is on air
                if feed not in wall:
                    if len(wall) >= WALL:
                        raise Refuse(409, f"The wall has room for {WALL} cameras. Take one out first")
                    why = self.why_not(feed)
                    if why:
                        raise Refuse(409, why)
                    wall = wall + [feed]
                self.wall = wall
            elif feed not in self.wall:
                raise Refuse(409, f"{self.name(feed)} is not on the wall")
            else:
                at, rest = self.wall.index(feed), [f for f in self.wall if f != feed]
                if what != "out":
                    rest.insert(0 if what == "main" else max(0, at + (1 if body.get("by") == 1 else -1)), feed)
                self.wall = rest
            changed = len(self.wall) > 1 and self.wall != self.feeds()
            self.next = "wall" if changed else None if self.next == "wall" else self.next
            self.save()

    def not_next(self, feed):
        """Forgets a camera that was lined up or chosen for the wall."""
        self.wall = [f for f in self.wall if f != feed]
        if self.next == feed or self.next == "wall" and (len(self.wall) < 2 or self.wall == self.feeds()):
            self.next = None

    def recaption(self, feed, caption):
        with self.lock:
            if self.known_feed(feed) in self.feeds() and self.by_auto():
                self.direct()                        # it takes the words from the camera
            elif feed in self.feeds():
                self.air(self.with_feeds(self.live, [{**e, "caption": clean(caption, 60)} if e["feed"] == feed else e for e in self.entries()]))
                self.save()

    def set_focus(self, feed):
        with self.lock:
            if not self.live or not self.live["wall"] or feed not in self.feeds():
                raise Refuse(409, "Only a camera on the wall can be highlighted")
            self.air({**self.live, "focus": {"feed": feed, "n": self.new_id()}})
            self.save()

    def off(self, why="", alert=False, feed=None):
        """Everything off air, or with `feed` only this camera: the others on the wall stay."""
        with self.lock:
            if feed is not None and feed not in self.feeds():
                return
            if feed is not None and self.by_auto():
                return self.drop(feed, why)
            if feed is not None and self.live["wall"]:
                try:
                    self.air({**self.with_feeds(self.live, [e for e in self.entries() if e["feed"] != feed]), "without": self.live["without"] + [feed]})
                except OSError:                      # cannot write the shorter list: then rather nobody than the one who has to go
                    return self.off(why or "the disk is full", True)
                self.say(f"Off the wall: {self.name(feed)}" + (f", {why}" if why else ""), alert)
                return self.save()
            if not self.live:
                return self.put_live()               # nothing on air as far as we know: make sure of it
            name, self.live, self.source_bad_since = self.on_air_name(), None, {}
            self.put_live()
            self.say(f"Off air: {name}" + (f", {why}" if why else ""), alert)
            self.save()

    def take_out(self, feed):
        """The director takes one camera off the wall, at once."""
        with self.lock:
            if self.known_feed(feed) not in self.feeds():
                raise Refuse(409, f"{self.name(feed)} is not on air")
            if self.by_auto():                       # else it would soon bring this one back
                return self.order({"do": "hide", "n": self.camera_of(feed).n})
            self.drop(feed)
            self.not_next(feed)
            self.save()

    def set_next(self, feed):
        with self.lock:
            if feed == "wall":
                if len(self.wall) < 2:
                    raise Refuse(409, "Choose at least two cameras for the wall")
            elif feed is not None and self.feeds() == [self.known_feed(feed)]:
                raise Refuse(409, "That one is already on air")
            self.next = feed
            self.save()

    def set_camera(self, n, body):
        """Caption, message to the operator, ask for a photo, ticket on or off: whichever is in `body`."""
        with self.lock:
            c = self.cameras[n] if type(n) is int and n in self.keys else None
            if not c:
                raise Refuse(400, "There is no such camera")
            if "message" in body:
                c.message = clean(body["message"], 120)
            if body.get("photo") is True:
                c.ask += 1
            if isinstance(body.get("ai"), bool) and body["ai"] != c.ai:
                if body["ai"] and not (self.ai and c.guest):
                    raise Refuse(409, "Only guests who joined with a code can use AI on the host" if self.ai else "This server has no AI on the host")
                c.ai = body["ai"]
                self.say(f"Camera {n} " + ("may use AI on the host" if c.ai else "may no longer use AI on the host"))
            if body.get("tag") in ("party", "concert"):
                c.tag = body["tag"]
            if isinstance(body.get("counts"), bool) and body["counts"] != c.counts:
                c.counts = body["counts"]
                self.say(f"The passengers of camera {n} are " + ("counted again" if c.counts else "left out of the sum"))
            if "caption" in body:
                c.caption = clean(body["caption"], 60)
                self.recaption(c.feed, c.caption)
            if isinstance(body.get("enabled"), bool) and body["enabled"] != c.enabled:
                c.enabled = body["enabled"]
                self.changed.set()
                self.say(f"Ticket {n} switched " + ("back on" if c.enabled else "off"))
                if not c.enabled:
                    c.good_at, c.preview, c.checked, c.ride, c.grey, c.look = -1e9, b"", False, "", b"", None
                    self.drop(c.feed, "ticket switched off", hide=True)
                    self.not_next(c.feed)
            self.save()

    def set_gain(self, db):
        with self.lock:
            self.gain = round(number(db, -20, 12, self.gain), 1)
            self.put("live_gain", f"{self.gain:g}\n")
            self.save()

    def decide_photo(self, photo_id, approve, caption):
        with self.lock:
            p = next((p for p in self.photos if p["id"] == photo_id), None)
            if not p:
                raise Refuse(409, "That photo has already been decided")
            if approve:
                name = f"photos/{secrets.token_hex(8)}.png"
                os.replace(self.waiting(p), os.path.join(self.run, *name.split("/")))
                self.shown = (self.shown + [{"id": self.new_id(), "file": name, "caption":
                              clean(caption if isinstance(caption, str) else p["caption"], 60)}])[-KEEP_PHOTOS:]
                self.put("photos.jsonl", "".join(json.dumps(s, ensure_ascii=False) + "\n" for s in self.shown))
                keep = {os.path.basename(s["file"]) for s in self.shown}
                for old in os.listdir(os.path.join(self.run, "photos")):
                    if old not in keep:
                        os.remove(os.path.join(self.run, "photos", old))
            else:
                os.remove(self.waiting(p))
            self.photos.remove(p)
            self.say(f"Photo from camera {p['n']} " + ("goes on the screen" if approve else "rejected"))
            self.save()

    def photo_file(self, photo_id):
        with self.lock:
            p = next((p for p in self.photos if p["id"] == photo_id), None)
            if not p:
                raise Refuse(404, "Not found")
            with open(self.waiting(p), "rb") as f:
                return f.read()

    # ---- schedule

    def next_stop(self):
        now = self.now()
        return next((s for s in self.stops if s["at"] > now), None)

    def set_schedule(self, body):
        """Adds (no id), changes, or removes one entry."""
        with self.lock:
            entry = next((e for e in self.schedule if e["id"] == body.get("id")), None)
            if body.get("id") is not None and not entry:
                raise Refuse(409, "That entry no longer exists")
            if entry and body.get("remove") is True:
                self.release(entry)
                self.schedule.remove(entry)
                return self.save()
            stop = next((s for s in self.stops if s["name"] == body.get("stop")), None)
            if not stop:
                raise Refuse(400, "There is no such stop")
            more = body.get("more", entry["more"] if entry else [])
            if not isinstance(more, list) or len(more) >= WALL:
                raise Refuse(400, "Bad request")
            planned = [self.known_feed(f) for f in [body.get("feed"), *more]]
            if len(set(planned)) < len(planned):
                raise Refuse(400, "The same camera is there twice")
            new = {"id": entry["id"] if entry else max([0] + [e["id"] for e in self.schedule]) + 1,
                   "feed": planned[0], "more": planned[1:], "stop": stop["name"], "at": stop["at"],
                   "before": int(number(body.get("before"), -600, 3600, 75)),
                   "minutes": number(body.get("minutes"), 0.5, 120, 6),
                   "caption": clean(body.get("caption"), 60), "on": body.get("on") is True,
                   "status": "waiting", "retry": 0}
            end = new["at"] - new["before"] + new["minutes"] * 60
            if new["on"] and end <= self.now():
                raise Refuse(409, "That time has already passed")
            if entry:
                same = all(entry[k] == new[k] for k in ("feed", "more", "at", "before"))
                if entry["status"] == "open" and same and new["on"]:       # changed while on air: move the end only
                    new["status"] = "open"
                    if self.live and self.live["by"] == entry["id"]:
                        self.live["until"] = end
                else:
                    self.release(entry)
                self.schedule[self.schedule.index(entry)] = new
            elif len(self.schedule) >= 40:
                raise Refuse(409, "The schedule is full")
            else:
                self.schedule.append(new)
            self.schedule.sort(key=lambda e: (e["at"] - e["before"], e["id"]))
            self.save()

    def release(self, entry):
        """What is on air stays, but no longer closes by itself."""
        if self.live and self.live["by"] == entry["id"]:
            self.live.update(by=None, until=None)

    def keep_open(self):
        with self.lock:
            if self.live and self.live["by"] is not None and not self.by_auto():
                self.live.update(by=None, until=None)
                self.say("The schedule will not close this")
                self.save()

    # ---- the clock

    def tick(self):
        """Four times a second: closes what is lost or finished, opens what is due, and lets the automatic director decide."""
        with self.lock:
            now = self.now()
            if self.book.tidy(self.clock()):
                self.save()
            self.read_notes()
            self.direct()
            if "shut" not in self.can and not self.by_auto():          # the screen was exchanged for an older one
                for feed in filter(self.camera_of, self.feeds()):
                    self.off("the radio screen could not hide it at once", alert=True, feed=feed)
            why = self.trouble()
            if why:
                by = self.live["by"]
                for e in self.schedule:              # still inside its time: open again if the camera comes back
                    if by is not None and e["id"] == by:
                        e["status"], e["retry"] = "waiting", now + 30
                back = "wall" if self.live["wall"] else self.live["feed"]
                if back == "wall":
                    self.wall = self.feeds()
                self.off(why, alert=True)
                self.next = self.next or back        # one press brings it back
            elif self.live and self.live["until"] is not None and now >= self.live["until"]:
                self.off("schedule finished")
            for e in self.schedule:
                start = e["at"] - e["before"]
                end = start + e["minutes"] * 60
                if e["status"] == "open" and not (self.live and self.live["by"] == e["id"]):
                    e["status"] = "done"             # finished, or the director took over
                    self.save()
                if not e["on"] or e["status"] != "waiting" or now < start:
                    continue
                if now >= end:
                    e["status"] = "missed"
                    self.say(f"Schedule for {e['stop']}: {', '.join(map(self.name, [e['feed'], *e['more']]))} not there", alert=True)
                    self.save()
                elif now >= e["retry"] and any(self.due(f) for f in [e["feed"], *e["more"]]):
                    here = [f for f in [e["feed"], *e["more"]] if self.due(f)]
                    if len(here) > 1:                # who is late joins the wall later, see below
                        self.take_wall(here, {e["feed"]: e["caption"]}, by=e["id"], until=end)
                    else:
                        self.take(here[0], here[0] == e["feed"] and e["caption"] or None, by=e["id"], until=end)
                    e["status"] = "open"
                    self.save()
            self.late_ones()
            if self.live and self.mono() - self.saved_at > 30:
                self.save()                          # keeps "alive" fresh for a restart

    def late_ones(self):
        """A wall by schedule takes in the planned cameras that were late or lost, except those the director took out."""
        e = self.live and next((e for e in self.schedule if e["id"] == self.live["by"] and e["status"] == "open"), None)
        if not e or not e["more"]:
            return
        planned, on = [e["feed"], *e["more"]], self.feeds()
        feeds = [f for f in planned if f in on or self.due(f) and f not in self.live["without"]]
        if set(feeds) > set(on):
            without = self.live["without"]
            self.take_wall(feeds, {e["feed"]: e["caption"]}, by=e["id"], until=self.live["until"])
            self.live["without"] = without
            self.save()

    def trouble(self):
        """Why everything must go off air, or None. On a wall that is when all are lost; one that is lost leaves the others alone.
        The automatic director looks after its own."""
        if self.by_auto():
            return None
        bad = {e["feed"]: self.lost(e) for e in self.entries()}
        if bad and all(why and age >= LOST_AFTER for age, why in bad.values()):
            return next(iter(bad.values()))[1]
        for feed, (age, why) in bad.items():
            if len(self.feeds()) > 1 and age >= WALL_LOST_AFTER:
                self.off(why, alert=True, feed=feed)
                if self.live:
                    self.live["without"] = [f for f in self.live["without"] if f != feed]          # not the director's wish: the schedule may bring it back
                    if self.live["by"] is None and len(self.wall) > 1:
                        self.next = self.next or "wall"          # one press brings it back
        return None

    def lost(self, entry):
        """(seconds without a picture, why) for one feed on air."""
        m, camera, feed = self.mono(), self.camera_of(entry["feed"]), entry["feed"]
        note = self.live_note(entry)
        if note and note["state"] in ("starting", "failed"):
            bad = m - self.source_bad_since.setdefault(feed, m), note["reason"] or f"no picture for {LOST_AFTER} s"
        else:
            self.source_bad_since.pop(feed, None)
            bad = 0, ""
        if camera and m - camera.good_at > max(READY_WITHIN, bad[0]):
            bad = m - camera.good_at, "its program stopped answering" if m - camera.beat_at >= LOST_AFTER else f"no picture for {LOST_AFTER} s"
        return bad

    def read_notes(self):
        """live_source.sh leaves one small file per feed: {"state","reason","at"}."""
        for feed in {"obs", *self.feeds()}:
            try:
                path = os.path.join(self.run, "source", feed.replace("/", "_") + ".json")
                stamp = os.stat(path).st_mtime_ns
                if self.notes.get(feed, {}).get("stamp") != stamp:
                    with open(path, encoding="utf-8") as f:
                        d = json.load(f)
                    self.notes[feed] = {"stamp": stamp, "state": clean(d["state"], 20), "at": float(d["at"]),
                                        "reason": clean(d.get("reason"), 300)}
            except (OSError, ValueError, KeyError, TypeError):
                pass                                 # no such file, or not one of ours

    def live_note(self, entry):
        note = self.notes.get(entry["feed"])
        return note if note and note["at"] >= entry["since"] else None

    def screen(self):
        """What radio-screen says about itself in status.json: {"window","max","wall": {feed: state},"lead","age"}, or None if it is not
        running. Read again only when the file has changed."""
        path = os.path.join(self.run, "status.json")
        try:
            stat = os.stat(path)
            if (stat.st_mtime_ns, stat.st_size) != self.status[0]:
                self.status = (stat.st_mtime_ns, stat.st_size), self.read_screen(path)
        except OSError:
            return None
        age = time.time() - stat.st_mtime
        return {**self.status[1], "age": age} if age < 20 else None

    def read_screen(self, path):
        try:
            with open(path, encoding="utf-8") as f:
                d = json.loads(f.read(65536))
            states = ("live", "reconnecting", "starting", "lost", "left_out", "shutting", "shut")
            out = {"window": clean(d.get("window"), 20), "max": int(number(d.get("wall_max"), 1, WALL, WALL)), "lead": number(d.get("lead"), 0, 30, None),
                   "scene_until": number(d.get("scene_until"), 0, 1e10, 0),          # screen time; a screen that does not say it plays its scenes on time
                   "wall": {w["feed"]: w["state"] for w in d.get("wall") or [] if w["state"] in states and self.is_feed(w["feed"])}}
            can = d.get("can")                       # an older screen says nothing: then HIDE closes the whole wall, as that one needs it
            self.can = [x for x in ("shut", "train") if isinstance(can, list) and x in can]
            return out
        except (OSError, ValueError, KeyError, TypeError, AttributeError):
            return {"window": "", "max": WALL, "wall": {}, "lead": None}             # it runs, but does not say more

    def wants_obs(self):
        """OBS is lined up and not on air yet: look now and then whether its stream is there and small enough."""
        return self.next == "obs" or self.next == "wall" and "obs" in self.wall and "obs" not in self.feeds()

    def is_feed(self, feed):
        return feed == "obs" or bool(self.camera_of(feed))

    # ---- everything the page shows

    def state(self, watching=True):
        with self.lock:
            m, now, stop = self.mono(), self.now(), self.next_stop()
            if watching:                             # a page in a hidden tab needs no fresh pictures
                self.looked_at = m
            same = collections.Counter(self.alike(name) for name in [r["name"] for r in self.book.waiting()] +
                                       [self.cameras[n].label for n in self.keys])
            requests = [{**{k: r[k] for k in ("code", "name", "place", "note", "program")}, "age": max(0, int(self.clock() - r["at"])),
                         "twin": same[self.alike(r["name"])] > 1} for r in reversed(self.book.waiting())]
            on_air, obs, screen, rides = None, self.notes.get("obs"), self.screen(), self.rides()
            if self.live:
                parts = []
                for e in self.entries():
                    age, why = self.lost(e)
                    parts.append({"feed": e["feed"], "caption": e["caption"], "name": self.name(e["feed"]),
                                  "screen": screen["wall"].get(e["feed"], "") if screen else "", "warning": why and (
                                      why if e["feed"] == "obs" or age < READY_WITHIN else f"No picture for {int(age)} s.")})
                bad, wall = [p for p in parts if p["warning"]], len(parts) > 1
                on_air = {**{k: self.live[k] for k in ("feed", "caption", "since", "by", "until")}, "id": "+".join(self.feeds()), "wall": parts if wall else [],
                          "name": f"Wall of {len(parts)}" if wall else parts[0]["name"], "screen": parts[0]["screen"],
                          "seconds": max(0, int(self.clock() - self.live["since"])),
                          "closes_in": self.live["until"] and max(0, int(self.live["until"] - now)),
                          "warning": " ".join(f"{p['name']}: {p['warning'].rstrip('.')}." for p in bad) + (" The others stay." if bad and len(bad) < len(parts) else "")
                          if wall else bad[0]["warning"] + (f" Goes off air by itself at {LOST_AFTER} s." if self.live["feed"] != "obs" else "") if bad else ""}
            told, tally = self.told["cameras"], self.told["tally"]
            cameras = [{
                "id": self.board_id(c.n), "approved": self.approved(c), "previewed": self.looked(c), "hidden": c.hidden, "coming": tally.get(c.feed) == "next",
                "seconds": told.get(c.feed, {}).get("seconds", 0), "midnights": told.get(c.feed, {}).get("midnights", 0), "trouble": "shut" in self.can and told.get(c.feed, {}).get("trouble") or "",
                "n": c.n, "feed": c.feed, "label": c.label, "tag": c.tag,
                "guest": c.guest and {k: c.guest[k] for k in ("code", "name", "place", "note")}, "enabled": c.enabled, "instance": c.instance,
                "operator": c.operator, "version": c.version, "caption": c.caption, "message": c.message,
                "connected": m - c.beat_at <= GONE_AFTER, "ready": self.ready(c.feed), "state": c.state,
                "fps": round(c.fps, 1), "kbps": c.kbps, "audio_db": round(c.audio_db), "music": c.music,
                "seen": int(m - c.beat_at) if m - c.beat_at < 1e8 else None,
                "preview": c.preview_no if c.preview and m - c.preview_at < (90 if c.checked else 30) else 0,
                "ai": self.ai and c.guest and {"on": c.ai, "spent": self.ai.spent(c.guest["key"])},
                "paused": c.paused, "private": c.private,
                "aboard": c.aboard if c.ride and not c.paused and m - c.aboard_at < RIDE_GONE else None, "counts": c.counts,
                "checked": c.checked, "shared": len(c.addresses) > 1} for c in (self.cameras[n] for n in sorted(self.keys))]
            left, waiting = lambda at: max(1, int(at - now - self.auto["lead"])) if at else 0, [c for c in cameras if c["ready"] and not c["approved"] and not c["hidden"]]
            return {"auto": {"on": self.auto["auto"], "line": self.headline(), "hold": left(self.auto["hold"]), "rest": left(self.auto["rest"]),
                             "manual": bool(self.live) and not self.by_auto(), "waiting": len(waiting), "shut": "shut" in self.can},
                    "now": now, "on_air": on_air, "next": self.next, "wall": self.wall, "cameras": cameras,
                    "requests": requests, "door": self.book.open, "free": CAMERAS - len(self.keys), "video": self.video_ok is not False,
                    "ai": self.ai and {**self.ai.state(), "stopped": self.ai_stopped},
                    "obs": obs and {"state": obs["state"], "reason": obs["reason"],
                                    "age": max(0, int(time.time() - obs["at"]))},
                    "photos": self.photos, "gain": self.gain, "schedule": self.schedule, "screen": bool(screen),
                    "passengers": {"aboard": sum(rides.values()), "instances": sum(n > 0 for n in rides.values()), "peak": self.peak},
                    "wall_max": screen["max"] if screen else WALL,
                    "midnight": stop and {"name": stop["name"], "in": max(0, math.ceil(stop["at"] - now)),
                                          "index": self.stops.index(stop) + 1, "of": len(self.stops)},
                    "events": list(self.events)}

    @staticmethod
    def alike(name):
        """Names that look the same to a hurried reader."""
        plain = unicodedata.normalize("NFKD", name).casefold().translate(str.maketrans("0135", "oies"))
        return "".join(c for c in plain if c.isalnum()).replace("l", "i") or name


NOTHING_TOLD = {"tally": {}, "messages": {}, "cameras": {}}


def only_approvals(auto, hidden):
    """After a fault: a new memory with only who is approved and what they have had so far, as far as that can be read."""
    new = autodirector.fresh()
    try:
        new["auto"] = auto["auto"] is not False
        for feed, r in auto["cams"].items():
            new["cams"][feed] = {**autodirector.newcomer(str(r["id"])), "board": r["board"] is True and feed not in hidden,
                                 "time": number(r["time"], 0, 1e6), "big": int(number(r["big"], 0, 99)), "prints": int(number(r["prints"], 0, 99))}
    except (KeyError, TypeError, AttributeError, ValueError):
        pass
    return new


# ------------------------------------------------------------------------- web

class Server(http.server.ThreadingHTTPServer):
    daemon_threads = True
    request_queue_size = 64
    allow_reuse_address = os.name == "posix"         # on Windows it would let two servers share the port

    def __init__(self, port, desk, keys, page):
        self.desk, self.limits, self.page = desk, Buckets(desk.mono), page
        self.director = digest(keys["director"])
        self.busy, self.busy_lock, self.wrong = collections.Counter(), threading.Lock(), 0
        self.slots, self.open = threading.BoundedSemaphore(THREADS), {}
        self.checking, self.checked_at = threading.Lock(), -1e9

        def source(tag):                             # the page's one script and one style may run, by hash
            text = re.search(rf"<{tag}>(.*?)</{tag}>", page, re.S)[1]
            return "'sha256-%s'" % base64.b64encode(digest(text)).decode()
        self.policy = ("default-src 'none'; script-src %s; style-src %s; img-src blob:; connect-src 'self'; base-uri "
                       "'none'; form-action 'none'; frame-ancestors 'none'; require-trusted-types-for 'script'; "
                       "trusted-types 'none'" % (source("script"), source("style")))
        super().__init__(("127.0.0.1", port), Handler)

    def process_request(self, request, address):
        if not self.slots.acquire(blocking=False):
            try:
                request.settimeout(1)
                request.sendall(b"HTTP/1.1 503 Busy\r\nRetry-After: 2\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
            except OSError:
                pass
            return self.shutdown_request(request)
        self.open[request] = time.monotonic()
        try:
            super().process_request(request, address)
        except Exception:                            # no thread could be started
            self.open.pop(request, None)
            self.slots.release()
            raise

    def process_request_thread(self, request, address):
        try:
            super().process_request_thread(request, address)
        finally:
            self.open.pop(request, None)
            self.slots.release()

    def close_old(self):
        for request, since in list(self.open.items()):
            if time.monotonic() - since > CONNECTION_LIFE:
                try:
                    request.shutdown(socket.SHUT_RDWR)
                except OSError:
                    pass

    def handle_error(self, request, address):
        kind = sys.exc_info()[0]
        if not issubclass(kind, OSError):            # a visitor hanging up is not news
            log(f"request failed: {kind.__name__}")

    def check_obs(self):
        """While OBS is lined up: see now, not on air, whether the stream is there and small enough."""
        def work():
            try:
                subprocess.run([shutil.which("bash") or "bash", os.path.join(HERE, "live_source.sh"), "obs", "check"], timeout=20,
                               env={**os.environ, "RADIO_RUN": os.path.abspath(self.desk.run)},
                               stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
            except (OSError, subprocess.SubprocessError) as e:
                log(f"could not check OBS: {type(e).__name__}")
            finally:
                self.checked_at = time.monotonic()
                self.checking.release()
        if self.checking.acquire(blocking=False):
            threading.Thread(target=work, daemon=True).start()


class Handler(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    server_version, sys_version = "cameras", ""
    timeout = 10                                     # for each read or write
    unread = False                                   # a body we have not taken off the line
    camera = None                                    # whose ticket this request came with

    def log_message(self, *args):                    # request lines may hold anything; events are logged elsewhere
        pass

    def send_error(self, code, message=None, explain=None):          # used by the base class for broken requests
        self.close_connection = True
        self.answer(code, {"error": "Bad request"})

    # ---- one request

    def do(self):
        """No address may take all the places."""
        self.who, busy = self.address(), self.server.busy
        with self.server.busy_lock:
            busy[self.who] += 1
        try:
            self.work()
        finally:
            with self.server.busy_lock:
                busy[self.who] -= 1
                if not busy[self.who]:
                    del busy[self.who]

    def work(self):
        self.close_connection = True                 # nginx opens a new connection each time anyway
        self.unread = self.headers.get("Content-Length") not in (None, "0") or "Transfer-Encoding" in self.headers
        try:
            if self.server.busy[self.who] > THREADS_EACH or not self.server.limits.allow("address", self.who):
                raise Refuse(429, "Too many requests, wait a moment")
            path, _, self.query = self.path.partition("?")
            out = self.route(self.command, path)
            code, out = out if isinstance(out, tuple) and type(out[0]) is int else (200, out)
        except Refuse as e:
            code, out = e.code, {"error": e.text}
        except ai_host.No as e:
            code, out = e.code, e.out
        except (TimeoutError, socket.timeout):
            code, out = 408, {"error": "Too slow"}
        except ConnectionError:
            return
        except Exception as e:
            tb = e.__traceback__
            while tb.tb_next:
                tb = tb.tb_next
            log(f"error {type(e).__name__} in {tb.tb_frame.f_code.co_name} line {tb.tb_lineno}")
            code, out = 500, {"error": "Something went wrong on the server"}
        self.answer(code, out)

    do_GET = do_POST = do_PUT = do_HEAD = do_DELETE = do_OPTIONS = do_PATCH = do

    def answer(self, code, out):
        kind = "application/json"
        if isinstance(out, tuple):
            kind, out = out
        else:
            out = json.dumps(out, ensure_ascii=False).encode("utf-8", "replace")
        try:
            self.send_response(code)
            self.send_header("Content-Type", kind)
            self.send_header("Content-Length", str(len(out)))
            self.send_header("Connection", "close")
            for k, v in HEADERS.items():
                self.send_header(k, v)
            self.send_header("Content-Security-Policy", self.server.policy if kind.startswith("text/html")
                             else "default-src 'none'; sandbox")
            if code == 429:
                self.send_header("Retry-After", "5")
            self.end_headers()
            if self.command != "HEAD":
                self.wfile.write(out)
            self.wfile.flush()
            if self.unread:                          # let the sender read our answer before the line drops
                self.connection.shutdown(socket.SHUT_WR)
                self.connection.settimeout(1)
                until = time.monotonic() + 3
                while time.monotonic() < until and self.connection.recv(65536):
                    pass
        except OSError:
            pass

    def address(self, whole=64):
        """Whoever has an IPv6 connection has at least a whole /64, often a /48."""
        peer = self.client_address[0]
        if peer == "127.0.0.1" and self.headers.get("X-Real-IP"):    # set by nginx, never by the visitor
            try:
                ip = ipaddress.ip_address(self.headers["X-Real-IP"].strip())
                if ip.version == 6:
                    return str(ip.ipv4_mapped or ipaddress.ip_network((ip.packed, whole), strict=False))
                return str(ip)
            except ValueError:
                pass
        return peer

    def allowed(self, realm):
        """The ticket number, or True for the director. Anything else is refused, all in the same way."""
        bad = f"bad {realm}"
        if not self.server.limits.allow(bad, self.who, cost=0):
            raise Refuse(429, "Too many wrong keys, wait a minute")
        scheme, _, given = (self.headers.get("Authorization") or "").strip().partition(" ")
        given = given.strip()
        if realm == "director":
            if hmac.compare_digest(digest(given), self.server.director) and scheme.lower() == "director":
                return True
        else:
            m = re.fullmatch(r"([1-9]\d?)-([0-9A-Za-z]{1,64})", given, re.A)
            n, desk = int(m[1]) if m else 0, self.server.desk
            with desk.lock:
                right = hmac.compare_digest(guests.hashed(m[2] if m else ""), desk.keys.get(n, guests.NOBODY))
                if right and scheme.lower() == "ticket":
                    self.camera = desk.cameras[n]
                    self.still_there()
                    return n
        if given:
            self.server.limits.allow(bad, self.who)
            self.server.wrong += 1                   # logged once a minute, without addresses
        raise Refuse(401, "Wrong key" if realm == "director" else "Wrong ticket")

    def still_there(self):
        """Checked again after a long upload: the camera may have been removed, or its number given to somebody else."""
        desk, c = self.server.desk, self.camera
        if desk.cameras[c.n] is not c or c.n not in desk.keys:
            raise Refuse(401, "Wrong ticket")
        if not c.enabled:
            raise Refuse(403, "The director has switched this ticket off")

    def body(self, limit, seconds=8):
        lengths = self.headers.get_all("Content-Length") or []
        if "Transfer-Encoding" in self.headers or not lengths:
            raise Refuse(411, "Content-Length is required")
        if len(lengths) > 1 or not re.fullmatch(r"\d{1,12}", lengths[0].strip(), re.A):
            raise Refuse(400, "Bad Content-Length")
        left = int(lengths[0])
        if left > limit:
            raise Refuse(413, f"Too big, at most {limit // 1024} KB")
        until, parts = time.monotonic() + seconds, []
        while left:
            wait = until - time.monotonic()
            if wait <= 0:
                raise TimeoutError
            self.connection.settimeout(min(self.timeout, wait))
            part = self.rfile.read1(min(left, 65536))
            if not part:
                raise ConnectionError
            parts.append(part)
            left -= len(part)
        self.unread = False
        self.connection.settimeout(self.timeout)
        return b"".join(parts)

    def json(self, limit=JSON_LIMIT):
        try:
            d = json.loads(self.body(limit).decode("utf-8"))
        except (ValueError, RecursionError):
            raise Refuse(400, "Bad JSON") from None
        if not isinstance(d, dict):
            raise Refuse(400, "Bad JSON")
        return d

    # ---- addresses. No part of a URL is ever used as a file name.

    def route(self, method, path):
        desk = self.server.desk
        if path in ("/cam/", "/cam/api/hello", "/cam/api/beat", "/cam/api/preview", "/cam/api/photo"):
            want = {"/cam/": "GET", "/cam/api/hello": "POST", "/cam/api/beat": "POST"}.get(path, "PUT")
            if method != want:
                raise Refuse(405, "Wrong method")
            if path == "/cam/":
                return "text/html; charset=utf-8", self.server.page.encode("utf-8")
            return self.from_camera(path.rsplit("/", 1)[1])
        if path == "/cam/join" or path.startswith("/cam/join/"):
            return self.join(method, path[len("/cam/join/"):])
        if path == "/ai/look" and desk.ai:
            if method != "POST":
                raise Refuse(405, "Wrong method")
            return self.look(desk)
        if not path.startswith("/cam/api/"):
            raise Refuse(404, "Not found")
        self.allowed("director")
        what = path[len("/cam/api/"):]
        if method == "GET":
            if what == "state":
                return desk.state(watching=self.query != "hidden")
            if what == "stops":
                return {"stops": desk.stops}
            m = re.fullmatch(r"(preview|photo)/(\d{1,16})", what, re.A)
            if m and m[1] == "photo":
                return "image/png", desk.photo_file(int(m[2]))
            camera = desk.camera_of("cam/" + m[2]) if m else None
            if camera and camera.preview:
                return "image/jpeg", camera.preview
            raise Refuse(404, "Not found")
        if method != "POST" or what not in ("take", "off", "next", "wall", "focus", "caption", "camera", "gain", "photo_decide", "schedule", "keep",
                                            "request", "door", "throw_out", "ai_stop", "auto"):
            raise Refuse(404, "Not found")
        d = self.json()
        if what == "auto":
            said = desk.order(d)
            return {**desk.state(), "said": said}
        if what == "take":
            if "seen" not in d or not isinstance(d.get("caption"), str):
                raise Refuse(400, "Bad request")
            desk.take(d.get("feed"), d["caption"], seen=d["seen"])
        elif what == "off":
            if d.get("feed") is None:
                desk.off_air()
            else:
                desk.take_out(d["feed"])
        elif what == "wall":
            desk.set_wall(d)
        elif what == "caption":
            desk.recaption(d.get("feed"), d.get("caption"))
        elif what == "focus":
            desk.set_focus(d.get("feed"))
        elif what == "next":
            desk.set_next(d.get("feed"))
        elif what == "camera":
            desk.set_camera(d.get("n"), d)
        elif what == "gain":
            desk.set_gain(d.get("db"))
        elif what == "photo_decide":
            desk.decide_photo(d.get("id"), d.get("approve") is True, d.get("caption"))
        elif what == "schedule":
            desk.set_schedule(d)
        elif what == "keep":
            desk.keep_open()
        elif what == "request":
            desk.answer_request(d.get("code"), d.get("accept") is True, d.get("tag"))
        elif what == "door":
            desk.set_door(d.get("open"), d.get("refuse_all") is True)
        elif what == "throw_out":
            desk.throw_out(d.get("n"))
        elif what == "ai_stop":
            desk.stop_ai(d.get("stop") is not False)
        if what in ("next", "wall") and desk.wants_obs():
            self.server.check_obs()
        return desk.state()

    def join(self, method, code):
        """The only place where somebody without a key can leave something here."""
        limits, desk = self.server.limits, self.server.desk
        if self.headers.get("Origin"):               # a web page making its visitors' browsers ask for it
            raise Refuse(403, "Only the camera program can ask to join")
        if not code:
            if method != "POST":
                raise Refuse(405, "Wrong method")
            if not limits.allow("join", self.address(48)):
                raise Refuse(429, "Too many tries, wait a minute")
            d = self.json(JOIN_LIMIT)
            try:
                check_version(clean(d.get("program"), 20))
            except Refuse as e:                      # the published beta 1 shows our sentence for a 400 only, for a 426 just the number
                raise Refuse(400, e.text) from None
            return desk.join(d, self.address(48))
        if method not in ("GET", "DELETE"):
            raise Refuse(405, "Wrong method")
        if not limits.allow("join", self.address(48), cost=0):
            raise Refuse(429, "Too many tries, wait a minute")
        scheme, _, key = (self.headers.get("Authorization") or "").strip().partition(" ")
        there = guests.CODE.fullmatch(code) and scheme.lower() == "guest"
        out = desk.ask_request(code, key.strip()[:100], method == "DELETE") if there else None
        if not out:
            limits.allow("join", self.address(48))
            return 404, {"state": "gone", "message": "The server does not know this request", "error": "Not found"}
        if not limits.allow("poll", code):
            raise Refuse(429, "Asked too often, every 10 seconds is enough")
        return out

    def from_camera(self, what):
        desk, n = self.server.desk, self.allowed("ticket")
        if not self.server.limits.allow(what, n):
            raise Refuse(429, "Too often")
        if what != "hello":                          # also after a restart: the version it gave last time was kept
            check_version(self.camera.version)
        if what == "photo":
            return self.photo(desk, n)
        got = self.body(PREVIEW_LIMIT) if what == "preview" else self.json()
        if what == "hello":
            check_version(clean(got.get("version"), 20))
        with desk.lock:
            self.still_there()
            return desk.beat(n, got, self.who) if what == "beat" else getattr(desk, what)(n, got)

    def look(self, desk):
        """One small picture to the AI that the host pays for. Nothing but the picture is taken from the guest."""
        n = self.allowed("ticket")
        if not self.server.limits.allow("look", n):
            raise ai_host.No(429, "wait", "Too often", ai_host.EVERY)
        who = desk.ai_who(self.camera)
        with desk.ai.turn(who):
            jpeg = ai_host.plain_jpeg(self.body(ai_host.PICTURE_LIMIT))
            for last in (False, True):               # asked again before the money and before the answer goes out
                with desk.lock:
                    self.still_there()
                    desk.ai_who(self.camera)
                if last:
                    return shot
                shot = desk.ai.ask(who, jpeg)

    def photo(self, desk, n):
        try:
            query = urllib.parse.parse_qs(self.query[:2000], max_num_fields=5, errors="replace")
        except ValueError:
            raise Refuse(400, "Bad caption") from None
        with desk.lock:
            self.still_there()
            desk.photo_room(n)
        try:
            png = to_png(self.body(PHOTO_LIMIT, seconds=60))
            with desk.lock:
                self.still_there()
                return desk.photo(n, png, query.get("caption", [""])[0])
        finally:
            self.camera.sending_photo = False


# ------------------------------------------------------------------------ start

def load_keys(path):
    if os.name == "posix" and os.stat(path).st_mode & 0o077:
        sys.exit(f"{path} can be read by others. Run: chmod 600 {path}")
    with open(path, encoding="utf-8") as f:
        keys = json.load(f)
    everyone = [keys["director"], *([keys["api"]] if "api" in keys else [])] + [c["key"] for c in keys["cameras"]]
    if len(set(everyone)) != len(everyone) or not all(re.fullmatch(r"[A-Z2-9]{24}", k) for k in everyone):
        sys.exit("cameras.json: every key must be different and 24 characters of A-Z 2-9. Make it with make_keys.py")
    numbers = [c["n"] for c in keys["cameras"]]
    if not all(type(n) is int and 1 <= n <= CAMERAS for n in numbers) or len(set(numbers)) != len(numbers):
        sys.exit(f"cameras.json: camera numbers go from 1 to {CAMERAS}, each only once")
    if not re.fullmatch(r"[A-Z2-9]{24}", keys.get("api", "")):
        sys.exit("cameras.json has no key for the video server yet. Run make_keys.py, it adds one")
    return keys


def load_stops(path):
    with open(path, encoding="utf-8") as f:
        return sorted(({"name": s["name"], "at": calendar.timegm(time.strptime(s["utc"], "%Y-%m-%dT%H:%M:%SZ")), "big": s.get("big") is True}
                       for s in json.load(f)), key=lambda s: s["at"])


def load_scenes(path):
    """When a scene is in the picture, in screen time: [(from, to)]. The file is a list of ["2026-12-31T12:00:00Z", seconds]. Without it visits wait for nothing."""
    try:
        with open(path, encoding="utf-8") as f:
            return sorted((at, at + seconds) for at, seconds in ((calendar.timegm(time.strptime(g[0], "%Y-%m-%dT%H:%M:%SZ")), float(g[1])) for g in json.load(f)))
    except (OSError, ValueError, TypeError, IndexError) as e:
        log(f"scenes.json cannot be used ({type(e).__name__}): camera visits do not wait for the scenes")
        return []


def main():
    places = [os.path.join(HERE, *p) for p in (("stops.json",), ("assets", "stops.json"), ("..", "assets", "stops.json"), ("..", "design", "stops.json"))]
    p = argparse.ArgumentParser(description="Platform Camera server")
    p.add_argument("--run", required=True, help="the radio's run folder")
    p.add_argument("--config", help="site.conf, if it is not in one of the usual places")
    p.add_argument("--stops", default=next((s for s in places if os.path.exists(s)), places[0]))
    p.add_argument("--clock-offset", type=float, default=0, help="seconds, for a rehearsal")
    a = p.parse_args()
    site = settings.read(a.config)
    os.environ["PLATFORM_CAMERA_CONF"] = site.path   # live_source.sh reads the same file
    os.umask(0o077)
    sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    os.makedirs(a.run, exist_ok=True)
    os.makedirs(site.data, exist_ok=True)
    keys, stops = load_keys(os.path.join(site.data, "cameras.json")), load_stops(a.stops)
    with open(os.path.join(HERE, "director.html"), encoding="utf-8") as f:
        page = f.read()
    lock = open(os.path.join(a.run, "cameras.lock"), "w")
    if os.name == "posix":
        import fcntl
        try:
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            sys.exit("already running")
    stopping = threading.Event()
    signal.signal(signal.SIGTERM, lambda *_: stopping.set())
    signal.signal(signal.SIGINT, lambda *_: stopping.set())
    desk = Desk(a.run, keys, stops, offset=a.clock_offset, data=site.data, schedule=site.schedule,
                rtsp=f"rtsp://{site.host}:{site.rtsp_port}", form=site.form, scenes=load_scenes(os.path.join(HERE, "scenes.json")))
    if not any(s["big"] for s in stops):
        log("stops.json does not say which midnights are big: the automatic director treats all as small ones")
    ai_key = ai_host.key_of(site.data, log)
    if ai_key:
        desk.ai = ai_host.Host(site.data, ai_key, site.ai_limit_total, site.ai_limit_guest, site.ai_from, site.ai_until, site.ai_price_in,
                               site.ai_price_out, alert=desk.alarm, stop=lambda why: desk.stop_ai(True, why))
        del ai_key
        log("AI on the host is available for guests the owner switches on")
    server = Server(site.page_port, desk, keys, page)
    with open(os.path.join(a.run, "cameras.pid"), "w") as f:
        f.write(str(os.getpid()))
    threading.Thread(target=server.serve_forever, daemon=True).start()
    video_server.start(desk, site.rtsp_port, site.api_port, keys["api"], log)
    log(f"cameras ready on 127.0.0.1:{site.page_port}, {len(desk.keys)} of {CAMERAS} cameras have an owner")
    minute = time.monotonic()
    while not stopping.wait(0.25):
        try:
            desk.tick()
            desk.count()
            server.close_old()
            if time.monotonic() - minute > 60:
                minute = time.monotonic()
                if server.wrong:
                    log(f"{server.wrong} requests with a wrong key")
                    server.wrong = 0
            if desk.wants_obs() and time.monotonic() - server.checked_at > 6:
                server.check_obs()
        except Exception as e:                       # try again next time; never stop guarding what is on air
            log(f"tick failed: {type(e).__name__}: {e}")
            stopping.wait(1)
    server.shutdown()
    with desk.lock:                                  # with nobody left to guard it, nothing stays on air
        desk.save()
        desk.live = None
        desk.put_live()
    log("stopped")


if __name__ == "__main__":
    main()
