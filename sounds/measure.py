"""Renders the sound of every big midnight with and without our cues, and measures how far the cues stay below the music.

Leaves preview/midnight_<place>.wav (10 s before to 35 s after) to listen to.
"""
import datetime
import json
import os
import subprocess
import sys
import wave

import numpy as np
from scipy.signal import butter, sosfilt

HERE = os.path.dirname(os.path.abspath(__file__))
NYE = os.path.join(HERE, "..")
EXE = os.path.join(NYE, "screen", "target", "release", "radio-screen.exe")
SR = 44100
hp = butter(2, 100, "high", fs=SR, output="sos")


def render(at, seconds, off):
    script, out = os.path.join(NYE, "preview", "sound.tmp.jsonl"), os.path.join(NYE, "preview", "sound.tmp.pcm")
    with open(script, "w") as f:
        f.write(json.dumps({"t": 0, "flags": ["sounds_off"] if off else []}) + "\n")
    subprocess.run([EXE, "--assets", os.path.join(NYE, "assets"), "--offline", "--pcm", os.path.join(NYE, "server", "sample.pcm"),
                    "--at", at, "--seconds", str(seconds), "--script", script, "--audio-out", out], check=True)
    x = np.fromfile(out, "<i2").reshape(-1, 2)
    os.remove(script)
    os.remove(out)
    return x


def rms(x, seconds):
    n = round(SR * seconds)
    s = np.cumsum(np.concatenate([np.zeros(n), (sosfilt(hp, x, axis=0) ** 2).mean(1)]))
    return 10 * np.log10((s[n:] - s[:-n]) / n + 1e-12)


stops = json.load(open(os.path.join(NYE, "assets", "stops.json"), encoding="utf8"))
stops = stops if isinstance(stops, list) else stops["stops"]
print("dB below the music (3 s loudness), loudest 300 ms; three different moments of the music")
print("place              latch               bell and voice      voice alone         volleys             everything")
only = sys.argv[1:]
for s in (s for s in stops if s.get("big") and (not only or s["scene"] in only)):
    rows = []
    for lead in (10, 17, 24):       # another part of the sample under each
        t0 = datetime.datetime.fromisoformat(s["utc"].replace("Z", "+00:00")) - datetime.timedelta(seconds=lead)
        at = t0.strftime("%Y-%m-%dT%H:%M:%SZ")
        mix, music = render(at, lead + 35, False), render(at, lead + 35, True)
        cue = (mix.astype(float) - music) / 32768
        d = rms(cue, 0.3) - rms(music / 32768, 3)
        part = lambda a, b: d[round((lead + a) * SR):round((lead + b) * SR)].max()
        rows.append([part(-3.1, -0.1), part(0, 2), part(2.6, 5.4), part(12, 35), d[4 * SR:].max()])
        if lead == 10:
            keep = mix
    name = s["scene"]
    print(f"{name:<14}" + "  ".join("/".join(f"{r[i]:6.1f}" for r in rows).rjust(18) for i in range(5)))
    with wave.open(os.path.join(NYE, "preview", f"midnight_{name}.wav"), "wb") as w:
        w.setnchannels(2)
        w.setsampwidth(2)
        w.setframerate(SR)
        w.writeframes(keep.tobytes())
