"""python eval.py [scenario ...] [key=value for the canceller]"""
import re, sys, subprocess, csv, zlib
from sim import *
from concurrent.futures import ThreadPoolExecutor
EXE = os.path.join(HERE, "..", "target", "release", "examples", "run.exe"); LAT = 2048
S = {
 "quiet_none":   dict(delay=7.3, vol=-12),                                       # echo only, head turning
 "stereo_none":  dict(delay=4.1, vol=-6, pan="stereo"),                          # flat stereo, no room
 "voice-15":     dict(delay=7.3, vol=-12, voice=-15),
 "voice-5":      dict(delay=12.6, vol=-12, voice=-5, reverb=-14),
 "voice0":       dict(delay=18.2, vol=-12, voice=0, seed=2),
 "voice+5":      dict(delay=9.9, vol=-16, voice=5, seed=3),
 "voice+10":     dict(delay=27.4, vol=-18, voice=10, seed=4),
 "voice+18":     dict(delay=11, vol=-26, voice=18, seed=7),
 "stereo_v0":    dict(delay=4.1, vol=-8, pan="stereo", voice=0),
 "talk_first":   dict(delay=15.0, vol=-14, voice=5, talk=0, seed=5),              # people talk from the first second
 "fast_head":    dict(delay=6.0, vol=-12, voice=0, speed=4, seed=6),
 "drift200ppm":  dict(delay=8.0, vol=-12, voice=0, rate=[(0, 75, 2e-4)]),
 "rate0.5%":     dict(delay=8.0, vol=-12, voice=0, rate=[(12, 16, 5e-3), (30, 34, -5e-3), (45, 50, 3e-3)]),
 "jump":         dict(delay=8.0, vol=-12, voice=0, talk=5, jumps=[(25, 3.7), (50, -6.2)]),
 "jump_none":    dict(delay=8.0, vol=-12, jumps=[(25, 3.7), (50, -6.2)]),
 "vol5%":        dict(delay=8.0, vol=-26, amb=-20),
 "loud":         dict(delay=3.0, vol=-1, voice=-3, reverb=-10),
 "jump_v5":      dict(delay=20.0, vol=-14, voice=5, talk=5, seed=8, jumps=[(25, -3.3), (50, 5.1)], rate=[(27, 33, 3e-3)]),
 "pause":        dict(delay=8.0, vol=-12, voice=0, talk=5, off=[(25, 45)]),
 "nocodec":      dict(delay=7.3, vol=-12, codec=False, amb=-50),
 "nocodec_st":   dict(delay=4.1, vol=-6, pan="stereo", codec=False, amb=-50),
 "nocodec_v0":   dict(delay=7.3, vol=-12, voice=0, codec=False, amb=-50),
 "late_start":   dict(delay=8.0, vol=-12, voice=0, talk=5, off=[(0, 30)]),
 "world_music":  dict(delay=8.0, vol=-12, voice=0, music=-6),
 "absent_music": dict(delay=None, vol=-12, voice=0, talk=1, music=0),
 "absent_quiet": dict(delay=None, vol=-12, amb=-30),
 "absent":       dict(delay=None, vol=-12, voice=0, talk=1),
}
def make(name):
    s = S[name]; f = os.path.join(DATA, f"{name}_{zlib.crc32((repr(s) + open(os.path.join(HERE, 'sim.py')).read()).encode()):08x}")
    if not os.path.exists(f + ".npz"):
        r, m, v, c = build(s); m.tofile(f + ".mic"); np.savez(f + ".npz", v=v, c=c)
    return f
def sisdr(x, v):
    x, v = x.ravel().astype(np.float64), v.ravel().astype(np.float64); a = x @ v / (v @ v + 1e-20); return 10 * np.log10((a * a * (v @ v)) / (np.sum((x - a * v) ** 2) + 1e-20) + 1e-20)
def run(name, opts=(), tag=""):
    f = make(name); o = f + tag + ".out"
    subprocess.run([EXE, os.path.join(DATA, "ref.f32"), str(PRE), f + ".mic", o, o + ".csv", *opts], check=True)
    z = np.load(f + ".npz"); m = np.fromfile(f + ".mic", np.float32).reshape(-1, 2); y = np.fromfile(o, np.float32).reshape(-1, 2); n = len(m) - LAT
    return m[:n], y[LAT:], z["v"][:n], z["c"][:n], list(csv.DictReader(open(o + ".csv")))
def report(name, opts=()):
    m, y, v, c, tr = run(name, opts); s = S[name]; q = lambda a, b: slice(int(a * SR), min(int(b * SR), len(m)))
    lock = next((float(r["t"]) for r in tr if r["phase"] == "Locked"), None)
    txt = f"{name:12s} lock {lock if lock is not None else '-':>5} "
    t0 = s.get("talk", 20.0) if s.get("voice") is not None else 74
    if t0 > 12: w = q(6, t0); txt += f"| echo only: {20*np.log10(rms(m[w]-v[w])/rms(y[w]-v[w])):5.1f} dB "
    if s.get("voice") is not None:
        w = q(max(t0, 6), 74); txt += f"| talk: echo -{20*np.log10(rms(m[w]-v[w])/rms(y[w]-v[w])):4.1f} dB, SDR {sisdr(m[w],v[w]):5.1f} -> {sisdr(y[w],v[w]):5.1f} (codec limit {sisdr(c[w],v[w]):4.1f}) "
    ph = []; [ph.append((r["phase"], float(r["t"]), r["delay"])) for r in tr if not ph or ph[-1][0] != r["phase"]]
    conf = [float(r["conf"]) for r in tr if r["phase"] == "Locked"]
    return txt + f"| conf {np.median(conf) if conf else 0:.2f} | " + " ".join(f"{p[:1]}@{t:.1f}" for p, t, d in ph)
if __name__ == "__main__":
    reference().tofile(os.path.join(DATA, "ref.f32"))
    SHORT = "short" in sys.argv; sys.argv = [a for a in sys.argv if a != "short"]
    names = [a for a in sys.argv[1:] if "=" not in a] or list(S); opts = [a for a in sys.argv[1:] if "=" in a]
    with ThreadPoolExecutor(8) as p:
        list(p.map(make, names))
        R = list(p.map(lambda n: report(n, opts), names))
        if "-s" in names: pass
        for r in R: print(r if not SHORT else re.sub(r".*?echo only: +([\d.]+) dB.*?(?:-> +([-\d.]+)|$).*", lambda m: f"{m[1]}/{m[2]}", r), end=" " if SHORT else "\n", flush=True)
        if SHORT: print()
