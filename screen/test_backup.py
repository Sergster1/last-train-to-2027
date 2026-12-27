"""Runs radio-screen live while its station dies and comes back, and measures what goes out.

    python test_backup.py [path to radio-screen] [--empty] [--off]     about 2 1/2 minutes

The songs are made here (MP3, OGG and FLAC with tags, much louder and much softer than the station). --empty: no songs, our own tune. --off: switched off, to compare.
Leaves two pictures, before and during the outage, beside the log it prints: test_backup_*.png.
"""
import json
import os
import shutil
import subprocess
import sys
import tempfile
import threading
import time

import numpy as np
from PIL import Image
from scipy.signal import butter, sosfilt

HERE = os.path.dirname(os.path.abspath(__file__))
args = [a for a in sys.argv[1:] if not a.startswith("--")]
empty = "--empty" in sys.argv
exe = args[0] if args else os.path.join(HERE, "target", "release", "radio-screen.exe")
pcm = os.path.join(HERE, "..", "server", "sample.pcm").replace("\\", "/")
W, H, SR = 1280, 720, 44100
FRAME = W * H * 3 // 2
PLAYS, BACK, END = 35, 85, 150  # the station's first connection lasts so long, it can be reached again, we stop


def songs(d):
    chord = "0.33*sin(2*PI*{0}*t)*(0.6+0.4*sin(2*PI*2*t))+0.33*sin(2*PI*{1}*t)+0.2*sin(2*PI*{2}*t)"
    for name, f, vol, tags in (("one.mp3", (262, 330, 392), 1.0, ("Loud song", "First artist")), ("two.ogg", (294, 370, 440), 0.08, ("Soft song", "Second artist")),
                               ("Third artist - No tags.flac", (220, 277, 330), 0.4, None)):
        meta = ["-metadata", "title=" + tags[0], "-metadata", "artist=" + tags[1]] if tags else ["-map_metadata", "-1"]
        subprocess.run(["ffmpeg", "-loglevel", "error", "-f", "lavfi", "-i", "aevalsrc='" + chord.format(*f) + "':d=20:s=44100", "-af",
                        f"volume={vol},adelay=1200:all=1,apad=pad_dur=2", "-ac", "2", *meta, os.path.join(d, name)], check=True)


def picture(yuv, path):
    y = np.frombuffer(yuv, np.uint8, W * H).reshape(H, W).astype(np.float32) - 16
    u, v = (np.frombuffer(yuv, np.uint8, W * H // 4, W * H + i * W * H // 4).reshape(H // 2, W // 2).repeat(2, 0).repeat(2, 1).astype(np.float32) - 128 for i in (0, 1))
    y *= 1.164
    rgb = np.stack([y + 1.793 * v, y - 0.213 * u - 0.533 * v, y + 2.112 * u], 2)
    Image.fromarray(rgb.clip(0, 255).astype(np.uint8)).save(path)


root = tempfile.mkdtemp(prefix="radio-backup-live-")
run, music, down = (os.path.join(root, n) for n in ("run", "backup", "down"))
os.makedirs(run), os.makedirs(music)
if not empty:
    songs(music)
with open(os.path.join(run, "now.json"), "w") as f:
    json.dump({"title": "A song of the station", "artist": "Its artist", "dj": "Somebody", "start": time.time(), "end": time.time() + 300, "listeners": 100}, f)
sound = os.path.join(root, "audio.pcm")
source = (f"test -e '{down}' && exit 1; exec ffmpeg -hide_banner -loglevel error -stream_loop -1 -readrate 1 -readrate_initial_burst 3 "
          f"-f s16le -ar 44100 -ac 2 -i '{pcm}' -t $(test -e '{down}2' && echo 500 || echo {PLAYS}) -f s16le pipe:1").replace("\\", "/")
log = open(os.path.join(root, "log"), "w+")
p = subprocess.Popen([exe, "--assets", os.path.join(HERE, "..", "assets"), "--run", run, "--source", source, "--video-out", "-", "--audio-out", sound],
                     stdout=subprocess.PIPE, stderr=log)
states, gaps, last, n, worst = [], [], None, 0, 0
start = time.time()
stamp = lambda: time.time() - start
while stamp() < END:
    left, parts = FRAME, []
    while left:
        b = p.stdout.read(min(left, 1 << 20))
        if not b:
            sys.exit(f"radio-screen ended early with {p.poll()}")
        parts.append(b)
        left -= len(b)
    n += 1
    now = time.time()
    if last is None:
        start = now
        steps = [(1, lambda: "--off" in sys.argv and open(os.path.join(run, "backup_off"), "w").close()), (PLAYS - 15, lambda: open(down, "w").close()), (PLAYS - 15, lambda: open(down + "2", "w").close()), (BACK, lambda: os.remove(down))]
        shots = [(20, "before"), (75, "during")]
    else:
        gaps.append((now - last, now - start))
    last = now
    if steps and now - start > steps[0][0]:
        steps.pop(0)[1]()
    if shots and now - start > shots[0][0]:
        picture(b"".join(parts), os.path.join(HERE, f"test_backup_{shots.pop(0)[1]}{'_empty' if empty else ''}.png"))
    if n % 30 == 0:
        try:
            s = json.load(open(os.path.join(run, "status.json")))
            worst = max(worst, s["ms_worst"])
            what = (s["backup"]["state"], s["backup"]["song"])
            if not states or states[-1][1] != what:
                states.append((round(now - start, 1), what))
        except (OSError, ValueError):
            pass
subprocess.run(["taskkill", "/F", "/T", "/PID", str(p.pid)], capture_output=True)
p.wait()
print("status:", *states, sep="\n   ")
log.seek(0)
print("log:", *[l.rstrip()[:200] for l in log][-20:], sep="\n   ")

a = np.fromfile(sound, "<i2")
a = a[:len(a) // 2 * 2].reshape(-1, 2) / 32768
w = SR // 100
level = np.sqrt((a[:len(a) // w * w].reshape(-1, w * 2) ** 2).mean(1))
silent, runs = level < 1e-3, []
for i, s in enumerate(silent):
    if s and (not i or not silent[i - 1]):
        runs.append([i / 100, 0])
    if s:
        runs[-1][1] += 0.01
runs = [r for r in runs if r[1] > 0.05 and r[0] > 8]
print("silences over 50 ms:", ", ".join(f"at {t:.2f} s for {d:.2f} s" for t, d in runs) or "none")
# The switch itself: our music begins before the end of the 20 s, softly.
hp = sosfilt(butter(2, 100, "high", fs=SR, output="sos"), a, axis=0)
loud = lambda x, y: 10 * np.log10((hp[int(x * SR):int(y * SR)] ** 2).mean() + 1e-15)
on = runs[0][0] + runs[0][1] if runs else 0
station = loud(10, 30)
print(f"station {station:.1f} dBFS; ours " + ", ".join(f"{loud(t, t + 4):.1f}" for t in np.arange(on + 3, BACK, 4)) + f"; station again {loud(END - 10, END - 1):.1f}")
print(f"peak {np.abs(a).max():.3f}, during the outage {np.abs(a[int(56 * SR):int(BACK * SR)]).max():.3f}")
print(f"largest step in the music {np.abs(np.diff(a[int(10 * SR):int(30 * SR), 0])).max():.3f}, from the end of the station to the end {np.abs(np.diff(a[int(33 * SR):, 0])).max():.3f}")
print(f"{n} frames in {last - start:.1f} s, slowest frame {worst} ms; longest waits " + ", ".join(f"{g * 1000:.0f} ms at {t:.1f} s" for g, t in sorted(gaps)[:-6:-1]))
ok = "--off" in sys.argv or len(runs) == 1 and 19.8 < runs[0][1] < 20.6 and np.abs(a).max() < 0.95 and max(gaps)[0] < 0.2
print("PASS" if ok else "FAIL")
time.sleep(2)
shutil.rmtree(root, ignore_errors=True)
sys.exit(not ok)
