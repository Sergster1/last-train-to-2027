"""Runs radio-screen live against a source that dies after 5 s and comes back, and checks that picture and sound never stop.

Usage: python test_restart.py [path to radio-screen] [seconds]
"""
import json
import os
import subprocess
import sys
import tempfile
import threading
import time

import numpy as np

HERE = os.path.dirname(os.path.abspath(__file__))
exe = sys.argv[1] if len(sys.argv) > 1 else os.path.join(HERE, "target", "release", "radio-screen.exe")
seconds = float(sys.argv[2]) if len(sys.argv) > 2 else 32
pcm = os.path.join(HERE, "..", "server", "sample.pcm").replace("\\", "/")
FRAME = 1280 * 720 * 3 // 2

with tempfile.TemporaryDirectory() as run:
    sound = os.path.join(run, "audio.pcm")
    # -re sends in real time; the readrate burst imitates the station's burst at connect.
    source = f"exec ffmpeg -hide_banner -loglevel error -readrate 1 -readrate_initial_burst 3 -f s16le -ar 44100 -ac 2 -t 8 -i '{pcm}' -f s16le pipe:1"
    p = subprocess.Popen([exe, "--assets", os.path.join(HERE, "..", "assets"), "--run", run, "--source", source,
                          "--video-out", "-", "--audio-out", sound], stdout=subprocess.PIPE)
    got, gaps, last = 0, [], None
    start = time.time()
    while time.time() - start < seconds:
        left = FRAME
        while left:
            b = p.stdout.read(min(left, 1 << 20))
            if not b:
                sys.exit(f"radio-screen ended early with {p.poll()}")
            left -= len(b)
        got += 1
        now = time.time()
        if last is None:
            start = now
        else:
            gaps.append(now - last)
        last = now
    took = last - start
    status = json.load(open(os.path.join(run, "status.json")))
    subprocess.run(["taskkill", "/F", "/T", "/PID", str(p.pid)], capture_output=True)
    p.wait()
    a = np.fromfile(sound, "<i2").reshape(-1, 2)

samples = len(a)
print("status", status)
got -= 1  # the first one starts the clock
print(f"{got} frames in {took:.2f} s ({got / took:.3f} fps), longest wait {max(gaps) * 1000:.0f} ms")
print(f"{samples} samples = {samples / 1470:.2f} frames")
mono = a.mean(1) / 32768
loud = np.array([np.sqrt((mono[i:i + 4410] ** 2).mean()) for i in range(0, samples - 4410, 4410)])
state, runs = loud > 1e-4, []
for i, s in enumerate(state):
    if not runs or runs[-1][0] != s:
        runs.append([s, i / 10, 0])
    runs[-1][2] += 0.1
print("music:", ", ".join(f"{'on' if s else 'off'} {t:.1f}s for {d:.1f}s" for s, t, d in runs))
# A click at an edge would be a jump much larger than the music's own.
edges = [int(t * 44100) for _, t, _ in runs[1:]]
jumps = [np.abs(np.diff(mono[max(0, e - 6000):e + 6000])).max() for e in edges]
print("largest step near each edge:", [round(float(j), 3) for j in jumps], "in the music:", round(float(np.abs(np.diff(mono)).max()), 3))
ok = samples % 1470 == 0 and abs(samples / 1470 - got) <= 40 and status["frames"] in range(status["expected_frames"] - 3, status["expected_frames"] + 4) and abs(got / took - 30) < 0.3 and status["source_restarts"] >= 1 and len(runs) >= 4
print("PASS" if ok else "FAIL")
sys.exit(not ok)
