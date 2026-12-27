"""Offline midnights with the test camera: when is the instance heard, and how loud against music and bell?

Every run is rendered twice, with run/live_sound as given and with "off"; the difference is the instance.
"""
import json
import os
import subprocess
import tempfile

import numpy as np
from scipy.signal import butter, sosfilt

HERE = os.path.dirname(os.path.abspath(__file__))
SR = 44100
hp = butter(2, 100, "high", fs=SR, output="sos")


def render(at, seconds, hear, cues=True):
    with tempfile.TemporaryDirectory() as d:
        script, out = os.path.join(d, "s.jsonl"), os.path.join(d, "a.pcm")
        with open(script, "w") as f:
            for e in ({"live": {"feed": "obs", "caption": "Rooftop 03"}}, {"live_sound": hear}, {"flags": [] if cues else ["sounds_off"]}):
                f.write(json.dumps({"t": 0, **e}) + "\n")
        subprocess.run([os.path.join(HERE, "target", "release", "radio-screen.exe"), "--assets", os.path.join(HERE, "..", "assets"), "--offline",
                        "--pcm", os.path.join(HERE, "..", "server", "sample.pcm"), "--at", at, "--seconds", str(seconds), "--live-test",
                        "--script", script, "--audio-out", out], check=True)
        return np.fromfile(out, "<i2").reshape(-1, 2).astype(np.int32)


def level(x, a, b):
    y = sosfilt(hp, x[round(a * SR):round(b * SR)] / 32768, axis=0)
    return 10 * np.log10((y ** 2).mean() + 1e-15)


def heard(x):
    """First and last second with any sound."""
    n = np.flatnonzero(x.any(1))
    return (n[0] / SR, n[-1] / SR) if len(n) else None


ok = True


def check(what, good, detail):
    global ok
    ok &= good
    print(("ok    " if good else "WRONG ") + what + ": " + detail)


T = 75  # seconds before midnight at which every run starts
for name, at in (("New York", "2027-01-01T04:58:45Z"), ("Athens (small)", "2026-12-31T21:58:45Z")):
    off, mid = render(at, 135, "off"), render(at, 135, "midnight")
    h = heard(mid - off)
    if "small" in name:
        check(name, h is None, "bit for bit the same as without instance sound" if h is None else str(h))
        continue
    check(name + ", heard from/to", h is not None and abs(h[0] - 15) < 0.3 and 46 < h[1] - T <= 49.1, f"T{h[0] - T:+.2f} s to T{h[1] - T:+.2f} s")
    music = render(at, 135, "off", cues=False)
    live = render(at, 135, "midnight", cues=False) - music
    bell = off - music
    for what, a, b in (("T-55 to T-15", 20, 60), ("our countdown, T-9 to T-1", 66, 74), ("the cheer, T+6 to T+15", 81, 90), ("T+20 to T+40", 95, 115)):
        d = level(live, a, b) - level(music, a, b)
        check(name + ", " + what, d < -2, f"instance {d:.1f} dB, music and all of ours together {level(mid, a, b) - level(music, a, b):+.1f} dB against the music")
    d = level(bell, 75, 75.3) - level(live, 75, 75.3)
    print(f"      bell at midnight is {d:+.1f} dB against the instance; latches before it {level(bell, 72, 72.3) - level(live, 72, 72.3):+.1f} dB")
at = "2026-12-28T20:00:00Z"
check('override "on", ordinary day', heard(render(at, 20, "on") - render(at, 20, "off")) is not None, "heard")
check("unknown word means midnight", heard(render(at, 20, "loud") - render(at, 20, "off")) is None, "silent")
print("PASS" if ok else "FAIL")
raise SystemExit(not ok)
