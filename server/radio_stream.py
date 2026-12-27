#!/usr/bin/env python3
"""Runs the radio screen: feeds live data to `radio-screen`, and its picture and sound to nginx-rtmp.

    station --> radio-screen (draws, mixes our sounds) --> ffmpeg (encodes) --> nginx-rtmp "radio"

Started and stopped by the `radio` script next to it. Needs no root. If radio-screen keeps failing,
the old screen (classic_stream.py) takes over, so the radio stays on. See nye/ENGINE.md.
"""
import fcntl
import html
import json
import os
import re
import shlex
import signal
import subprocess
import sys
import threading
import time
import urllib.error
import urllib.request

HERE = os.path.dirname(os.path.abspath(__file__))
RUN = os.path.join(HERE, os.environ.get("RADIO_RUN", "run"))
SOURCE = "https://stream.r-a-d.io/main.mp3"
API = "https://r-a-d.io/api"
LIVE = os.path.join(HERE, "live_source.sh")   # opens a live camera, see CAMERAS.md
DUBS = "/var/www/dubs/dubs.json"      # the dubs relay already knows the current /vrg/ thread
AGENT = {"User-Agent": "now-playing-card/1.0"}
POLL_THREAD = 12                      # seconds; 4chan asks for at least 10 between thread updates
KEEP_POSTS = 60
REPEAT = float(os.environ.get("RADIO_REPEAT", 40))   # seconds without a new post until an older one comes by again; 0 = never
FPS = 30

stopping = threading.Event()
procs = []
station_thread = ""                   # the station's own thread, as its API reports it


def log(msg):
    print(time.strftime("%Y-%m-%d %H:%M:%S"), msg, flush=True)


def put(name, text):
    """Atomic write: the screen may read at any moment."""
    path = os.path.join(RUN, name)
    with open(path + ".tmp", "w", encoding="utf-8") as f:
        f.write(text)
    os.replace(path + ".tmp", path)


def get_json(url, headers=None):
    req = urllib.request.Request(url, headers={**AGENT, **(headers or {})})
    with urllib.request.urlopen(req, timeout=10) as r:
        return json.load(r), r.headers.get("Last-Modified")


def clean(s):
    return " ".join("".join(c if c.isprintable() else " " for c in str(s or "")).split())


def number(v):
    return int(v) if isinstance(v, (int, float)) else 0


# ------------------------------------------------------------------ now playing

def poll_now_playing():
    global station_thread
    while not stopping.is_set():
        try:
            main = get_json(API)[0]["main"]
            artist, sep, title = (" " + clean(main.get("np"))).partition(" - ")     # "- Title" has no artist
            artist = artist.strip()
            if not sep:
                artist, title = "", artist
            station_thread = str(main.get("thread") or "")
            put("now.json", json.dumps({
                "title": title, "artist": artist, "dj": clean((main.get("dj") or {}).get("djname")),
                "start": number(main.get("start_time")), "end": number(main.get("end_time")),
                "listeners": number(main.get("listeners")),
            }, ensure_ascii=False))
        except Exception as e:            # keep the last song; the sound does not depend on this
            log(f"now-playing lookup failed: {e}")
        stopping.wait(10)


# ----------------------------------------------------------------- thread posts

def post_text(post):
    """Plain one-line text of a 4chan post, or "" if there is nothing to show."""
    s = str(post.get("com") or "").replace("<wbr>", "")
    s = re.sub(r"<s>.*?</s>", " [spoiler] ", s, flags=re.S)
    s = re.sub(r'<a [^>]*class="quotelink"[^>]*>.*?</a>', " ", s, flags=re.S)
    s = html.unescape(re.sub(r"<[^>]*>", "", re.sub(r"<br ?/?>", " ", s)))
    s = clean(s)                                     # links stay as they were posted
    return s if len(s) <= 400 else s[:399].rstrip() + "…"


class Wishes:
    """Posts that start with "wish:". Kept outside this folder, so they outlive restarts and new versions;
    the screen reads the copy in run/wishes.jsonl, one per line, oldest first."""

    def __init__(self, store):
        self.store, self.all = store, []
        try:
            with open(store, encoding="utf-8") as f:
                self.all = [json.loads(line) for line in f if line.strip()]
        except (OSError, ValueError) as e:
            if os.path.exists(store):
                log(f"wishes: {e}")
        self.seen = {(w["board"], w["no"]) for w in self.all}
        self.write()

    def write(self):
        put("wishes.jsonl", "".join(json.dumps(w, ensure_ascii=False) + "\n" for w in self.all))

    def add(self, board, no, text, when):
        """True if this post is a wish. Every post counts once."""
        m = re.match(r"\W{0,3}wish(?:es)?\s*[:\uff1a]\s*(\S.*)", text, re.I | re.S)
        if not m:
            return False
        if (board, no) not in self.seen:
            self.seen.add((board, no))
            wish = {"id": int(when * 1000) + len(self.all) % 1000, "board": board, "no": no, "text": m.group(1)[:200], "time": int(when)}
            self.all.append(wish)
            os.makedirs(os.path.dirname(self.store), exist_ok=True)
            with open(self.store, "a", encoding="utf-8") as f:
                f.write(json.dumps(wish, ensure_ascii=False) + "\n")
            self.write()
        return True


class Thread:
    """Watches whichever thread `find` names and returns posts added since the last look."""

    def __init__(self, tag, find, wishes=None):
        self.tag, self.find, self.wishes = tag, find, wishes
        self.where = self.last = self.modified = None

    def new_posts(self):
        where = self.find()                          # (board, number) or None
        if not where:
            return []
        moved = self.where is not None and where != self.where
        if where != self.where:
            self.where, self.last, self.modified = where, None, None
        try:
            data, modified = get_json("https://a.4cdn.org/%s/thread/%s.json" % where,
                                      {"If-Modified-Since": self.modified} if self.modified else None)
        except urllib.error.HTTPError as e:
            if e.code in (304, 404):                 # nothing new, or the thread is gone
                return []
            raise
        self.modified = modified
        posts = [p for p in data.get("posts", []) if isinstance(p.get("no"), int)]
        if not posts:
            return []
        if self.last is not None:
            fresh = [p for p in posts if p["no"] > self.last]
        elif moved:                                  # a new thread took over: do not lose its first minutes
            fresh = [p for p in posts[1:] if number(p.get("time")) > time.time() - 180]
        else:
            fresh = []                               # just switched on: only posts from now on
        self.last = max(p["no"] for p in posts)
        if self.wishes:                              # also wishes made while the radio was off
            for p in posts[1:]:
                self.wishes.add(self.tag, p["no"], post_text(p), number(p.get("time")) or time.time())
        return [(self.tag, p["no"], post_text(p)) for p in fresh]


class Repeats:
    """Recent posts, shown again while the thread is quiet: the one that has waited longest first."""

    def __init__(self, every=None):
        self.every, self.posts, self.last = REPEAT if every is None else every, {}, time.time()

    def add(self, board, no, text, shown=True):
        """A post; `shown` if it is crossing the screen now."""
        now = time.time()
        self.posts[board, no] = [now if shown else 0, text]
        if shown:
            self.last = now
        while len(self.posts) > 30:                  # the oldest posts leave
            del self.posts[min(self.posts, key=lambda k: k[1])]

    def fill(self, board, where):
        """Start with the end of the thread, so a quiet night does not start empty."""
        if where:
            for p in get_json("https://a.4cdn.org/%s/thread/%s.json" % where)[0].get("posts", [])[1:][-20:]:
                if post_text(p) and (board, p["no"]) not in self.posts:
                    self.add(board, p["no"], post_text(p), False)

    def due(self):
        """(board, no, text) if it is time to show an older post again, else None."""
        if not self.every or not self.posts or time.time() - self.last < self.every:
            return None
        k = min(self.posts, key=lambda k: (self.posts[k][0], k[1]))
        self.posts[k][0] = self.last = time.time()
        return (*k, self.posts[k][1])


found_on_a = [0.0, None]              # when we last searched /a/, and what we found


def find_station_thread():
    """The thread the station links to. Without a link (often just a picture), an /a/ thread that names the station."""
    m = re.fullmatch(r"https?://boards\.4chan(?:nel)?\.org/(\w+)/thread/(\d+)\S*", station_thread)
    if m:
        return m.groups()
    if time.time() - found_on_a[0] > 300:
        found_on_a[0] = time.time()
        found_on_a[1] = search_catalog(get_json("https://a.4cdn.org/a/catalog.json")[0])
    return found_on_a[1]


def search_catalog(pages):
    hits = [t for page in pages for t in page.get("threads", [])
            if re.search(r"\br/a/dio\b|\br-a-d\.io\b", f"{t.get('sub')} {html.unescape(re.sub('<[^>]*>', '', str(t.get('com'))))}", re.I)]
    best = max(hits, key=lambda t: number(t.get("last_modified")), default=None)
    return ("a", str(best["no"])) if best else None


def find_vrg_thread():
    with open(DUBS, encoding="utf-8") as f:
        no = json.load(f).get("thread_no")
    return ("vg", str(no)) if isinstance(no, int) else None


def poll_posts():
    wishes = Wishes(os.environ.get("RADIO_WISHES", os.path.expanduser("~/radio-data/wishes.jsonl")))
    threads = [Thread("a", find_station_thread, wishes), Thread("vrg", find_vrg_thread, wishes)]
    kept, next_id = [], int(time.time() * 1000)      # ids keep rising across restarts
    repeats, filled = Repeats(), set()
    put("posts.jsonl", "")
    while not stopping.wait(POLL_THREAD / len(threads)):
        thread = threads[0]
        threads.append(threads.pop(0))
        try:
            show = [(*p, False) for p in thread.new_posts() if p[2]]
            if thread.where and thread.tag not in filled:
                filled.add(thread.tag)
                repeats.fill(thread.tag, thread.where)
            for board, no, text, _ in show:
                repeats.add(board, no, text)
            again = None if show else repeats.due()
            if again:
                show = [(*again, True)]
            for board, no, text, repeated in show:
                next_id += 1
                kept.append(json.dumps({"id": next_id, "board": board, "no": no, "text": text,
                                        **({"wish": True} if (board, no) in wishes.seen else {}),
                                        **({"repeat": True} if repeated else {})}, ensure_ascii=False))
            if show:
                kept = kept[-KEEP_POSTS:]
                put("posts.jsonl", "\n".join(kept) + "\n")
        except Exception as e:                       # posts are decoration; never let them stop the radio
            log(f"/{thread.tag}/ posts: {e}")
            stopping.wait(20)


# --------------------------------------------------------------------- pipeline

def target():
    with open(os.path.join(HERE, "publish_key")) as f:
        return "rtmp://127.0.0.1:1935/%s/%s" % (f.read().strip(), os.environ.get("RADIO_STREAM", "radio"))


def start_pipeline():
    vr, vw = os.pipe()
    ar, aw = os.pipe()
    source = ("exec ffmpeg -hide_banner -nostdin -loglevel error -rw_timeout 15000000 -user_agent ffmpeg "
              f"-i {SOURCE} -map 0:a:0 -f s16le -ar 44100 -ac 2 pipe:1")
    screen = subprocess.Popen(
        [os.path.join(HERE, "radio-screen"), "--assets", os.path.join(HERE, "assets"), "--run", RUN,
         "--source", source, "--video-out", f"/dev/fd/{vw}", "--audio-out", f"/dev/fd/{aw}",
         *(["--live-source", "exec bash %s {feed} {w} {h} {pan}" % shlex.quote(LIVE)] if os.path.exists(LIVE) else []),
         *os.environ.get("RADIO_SCREEN_ARGS", "").split()],
        stdin=subprocess.DEVNULL, pass_fds=(vw, aw))
    encoder = subprocess.Popen(
        ["ffmpeg", "-hide_banner", "-nostdin", "-loglevel", "error",
         # Do not look ahead: while ffmpeg waits for more sound it reads no picture, and both sides stand still.
         "-probesize", "32", "-analyzeduration", "0", "-thread_queue_size", "64", "-f", "rawvideo", "-pix_fmt", "yuv420p", "-s", "1280x720", "-r", str(FPS),
         "-color_range", "tv", "-colorspace", "bt709", "-color_primaries", "bt709", "-color_trc", "bt709",
         "-i", f"/dev/fd/{vr}",
         "-probesize", "32", "-analyzeduration", "0", "-thread_queue_size", "512", "-f", "s16le", "-ar", "44100", "-ac", "2", "-i", f"/dev/fd/{ar}",
         "-map", "0:v", "-map", "1:a",
         "-c:v", "libx264", "-preset", "superfast", "-profile:v", "main", "-pix_fmt", "yuv420p",
         "-crf", "23", "-maxrate", "2300k", "-bufsize", "4600k", "-threads", "2",
         "-g", str(2 * FPS), "-keyint_min", str(2 * FPS), "-sc_threshold", "0",      # keyframe every 2 s = HLS piece
         "-colorspace", "bt709", "-color_primaries", "bt709", "-color_trc", "bt709",
         # Repeat the format description inside the picture. The RTSP relay outlives a restart of this encoder
         # and would otherwise keep announcing the old format: viewers then see only grey.
         "-bsf:v", "dump_extra=freq=keyframe",
         # Let the stream's clock go on across restarts: a relay that is still connected throws away
         # everything older than what it has already sent. (Fits FLV's 31 bits of milliseconds.)
         "-output_ts_offset", str(int(time.time()) % 2147000),
         "-c:a", "aac", "-b:a", "192k", "-f", "flv", target()],
        stdin=subprocess.DEVNULL, pass_fds=(vr, ar))
    for fd in (vr, vw, ar, aw):
        os.close(fd)
    return [screen, encoder]


def end(group):
    for p in group:
        if p.poll() is None:
            p.terminate()
    deadline = time.time() + 3                       # a live stream has nothing to save
    for p in group:
        try:
            p.wait(max(0.1, deadline - time.time()))
        except subprocess.TimeoutExpired:
            p.kill()
            p.wait()


def main():
    global procs
    os.chdir(HERE)
    os.makedirs(RUN, exist_ok=True)
    lock = open(os.path.join(RUN, "lock"), "w")
    try:
        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
    except BlockingIOError:
        sys.exit("already running")
    signal.signal(signal.SIGTERM, lambda *_: stopping.set())
    signal.signal(signal.SIGINT, lambda *_: stopping.set())
    with open(os.path.join(RUN, "pid"), "w") as f:
        f.write(str(os.getpid()))
    threading.Thread(target=poll_now_playing, daemon=True).start()
    threading.Thread(target=poll_posts, daemon=True).start()

    wait, quick_failures = 2, 0
    while not stopping.is_set():
        started = time.time()
        log("starting the screen")
        procs = start_pipeline()
        while not stopping.wait(0.5) and all(p.poll() is None for p in procs):
            pass
        codes = [p.poll() for p in procs]
        end(procs)
        if stopping.is_set():
            break
        lasted = time.time() - started
        wait, quick_failures = (2, 0) if lasted > 60 else (min(wait * 2, 30), quick_failures + 1)
        log(f"stopped after {lasted:.0f}s (screen {codes[0]}, encoder {codes[1]}), again in {wait}s")
        # The screen died by itself again and again: fall back. Encoder failures (nginx down) hit both alike.
        if quick_failures >= 3 and codes[0] not in (None, 0, 3):
            log("the new screen keeps failing: switching to the classic one")
            lock.close()
            os.execv(sys.executable, [sys.executable, os.path.join(HERE, "classic_stream.py")])
        stopping.wait(wait)
    log("stopped")


if __name__ == "__main__":
    main()
