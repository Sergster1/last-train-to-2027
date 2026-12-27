"""Measures a recording: frame timing, and the offset between each white flash and its tone (positive: sound late)."""
import os, subprocess, sys, numpy as np
F = os.environ.get("FFMPEG", "ffmpeg"); B = F[:F.lower().rindex("ffmpeg")]; f = sys.argv[1]
run = lambda *a: subprocess.run(a, capture_output=True, creationflags=0x08000000).stdout
def pts(s): return np.array([float(x.split(b",")[0]) for x in run(B + "ffprobe", "-v", "error", "-select_streams", s, "-show_entries", "packet=pts_time", "-of", "csv=p=0", f).split() if x[:1] != b"N"])
v, a = pts("v"), pts("a")
fr = np.frombuffer(run(B + "ffmpeg", "-v", "error", "-i", f, "-map", "0:v", "-vf", "scale=16:9,format=gray", "-fps_mode", "passthrough", "-f", "rawvideo", "-"), np.uint8).reshape(-1, 144).mean(1)
x = np.frombuffer(run(B + "ffmpeg", "-v", "error", "-i", f, "-map", "0:a", "-ac", "1", "-f", "f32le", "-"), np.float32)
n = min(len(v), len(fr)); v = np.sort(v[:n]); d = np.diff(v)
print(f"frames {n} in {v[-1]-v[0]:.2f} s = {(n-1)/(v[-1]-v[0]):.3f} fps; gaps ms min {d.min()*1e3:.1f} max {d.max()*1e3:.1f}; audio packets gap max {np.diff(a).max()*1e3:.1f} ms, audio length {len(x)/48000:.2f} s, span {a[-1]-a[0]:.2f} s")
lit = fr > (fr.min() + 255) / 2; flash = v[1:][lit[1:] & ~lit[:-1]]
t = np.arange(len(x)) / 48000; k = 240
c = np.abs(np.add.reduceat(x * np.exp(-2j * np.pi * 1000 * t), np.arange(0, len(x), k))) / k * 2
hit = c > c.max() * 0.35; on = np.flatnonzero(hit[1:] & ~hit[:-1]) + 1
tone = a[0] + on * k / 48000
off = np.array([(tone[np.argmin(abs(tone - q))] - q) * 1e3 for q in flash if len(tone)])
ok = abs(off) < 500
print(f"flashes {len(flash)}, tones {len(tone)}, tone level {20*np.log10(c.max()+1e-9):.0f} dBFS")
if ok.any():
    o = off[ok]; h = len(o) // 4 or 1
    print(f"sound minus picture: mean {o.mean():.0f} ms, min {o.min():.0f}, max {o.max():.0f}; first quarter {o[:h].mean():.0f}, last quarter {o[-h:].mean():.0f}")
if ok.any(): print("further off than 40 ms:", int((abs(o) > 40).sum()), " than 80 ms:", int((abs(o) > 80).sum()), " of", len(o), " picture rises late by a frame or more at those:", [int(x) for x in np.flatnonzero(abs(off) > 80)][:20])
if len(sys.argv) > 2: print("every 10th offset:", " ".join(f"{x:.0f}" for x in off[::10]))
