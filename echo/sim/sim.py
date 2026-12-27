"""Simulates what happens to the radio between our broadcast and the camera's sound feed.
radio 44.1k -> AAC 192k -> player (delay, drift, jumps, volume) -> room (turning head, reverb) + voices + ambience -> AAC 160k @48k -> 44.1k"""
import ctypes, os, subprocess, wave, tempfile, sys
import numpy as np
from scipy.signal import resample_poly, lfilter, butter, fftconvolve
k32 = ctypes.windll.kernel32
k32.GetCurrentProcess.restype = ctypes.c_void_p
k32.SetProcessAffinityMask(ctypes.c_void_p(k32.GetCurrentProcess()), ctypes.c_size_t(0xFFFF0000))
k32.SetPriorityClass(ctypes.c_void_p(k32.GetCurrentProcess()), 0x4000)
HERE = os.path.dirname(os.path.abspath(__file__)); DATA = os.path.join(HERE, "data")
NYE = os.path.dirname(os.path.dirname(HERE)); PRE = 46.0; DUR = 75.0
SR = 44100; SP = 48000

def ff(args, data=None):
    return subprocess.run(["ffmpeg", "-v", "error", "-y", *args], input=data, stdout=subprocess.PIPE, check=True).stdout
def variant(flt):
    b = ff(["-f", "s16le", "-ar", "44100", "-ac", "2", "-i", os.path.join(NYE, "server", "sample.pcm"), "-af", flt, "-f", "f32le", "-ar", "44100", "-ac", "2", "-"])
    return np.frombuffer(b, np.float32).reshape(-1, 2).copy()
def reference():
    """Radio of PRE + DUR + spare seconds. The original 40 s appear exactly once, inside the measured part; everything else
    is pitch- and tempo-shifted, so no passage is a delayed copy of another."""
    p = os.path.join(DATA, "ref.npy")
    if os.path.exists(p): return np.load(p)
    o = variant("anull")
    a = variant("asetrate=52446,aresample=44100,atempo=0.93")
    b = variant("asetrate=39289,aresample=44100,atempo=1.04,pan=stereo|c0=c1|c1=c0")
    c = variant("asetrate=46722,aresample=44100,atempo=0.88")
    x = np.concatenate([c, b])[-int(PRE * SR):]
    x = np.concatenate([x, o, a, b[:SR * 10]])
    np.save(p, x); return x
def aac(x, sr, kbps, out_sr=None):
    out_sr = out_sr or sr
    f = tempfile.mktemp(suffix=".m4a", dir=DATA)
    ff(["-f", "f32le", "-ar", str(sr), "-ac", "2", "-i", "-", "-c:a", "aac", "-b:a", f"{kbps}k", f], np.clip(x, -1, 1).astype(np.float32).tobytes())
    y = np.frombuffer(ff(["-i", f, "-f", "f32le", "-ar", str(out_sr), "-ac", "2", "-"]), np.float32).reshape(-1, 2)
    os.remove(f)
    n = round(len(x) * out_sr / sr); r = np.zeros((n, 2), np.float32); m = min(n, len(y)); r[:m] = y[:m]
    return r
def rms(x): return np.sqrt(np.mean(np.square(x, dtype=np.float64)) + 1e-20)
def db(x): return 10 ** (x / 20)

def at(x4, t):
    """x4 is a 4x oversampled mono signal at 4*SR; linear interpolation at times t (s)."""
    return np.interp(t * 4 * SR, np.arange(len(x4)), x4, left=0, right=0)
def heading(t, rng, speed):
    """Degrees. Holds, then turns 20-120 degrees within 0.3-1.5 s, plus a little sway."""
    kt, kv = [0.0], [0.0]; v = 0.0
    while kt[-1] < t[-1]:
        h = rng.uniform(1, 6) / speed; kt.append(kt[-1] + h); kv.append(v)
        v = np.clip(v + rng.choice([-1, 1]) * rng.uniform(20, 120), -150, 150); d = rng.uniform(.3, 1.5)
        u = np.linspace(.1, 1, 10); v0 = kv[-1]
        kt += list(kt[-1] + d * u); kv += list(v0 + (v - v0) * (3 * u ** 2 - 2 * u ** 3))
    return np.interp(t, kt, kv) + 1.5 * np.sin(2 * np.pi * .37 * t) + 1.0 * np.sin(2 * np.pi * .83 * t + 1)

def path(ref, s, rng):
    """Echo as heard in the instance, 48k, time 0 = PRE seconds into the reference."""
    n = int(DUR * SP); t = np.arange(n) / SP
    rate = np.zeros(n)
    for (t0, t1, r) in s.get("rate", []): rate[(t >= t0) & (t < t1)] = r
    d = s["delay"] + np.cumsum(rate) / SP
    for (tj, dj) in s.get("jumps", []): d[t >= tj] += dj
    src = PRE + t - d
    dec = aac(ref, SR, 192) if s.get("codec", True) else ref
    up = [resample_poly(dec[:, c], 4, 1) for c in (0, 1)]
    mode = s.get("pan", "head")
    if mode == "stereo": out = np.stack([at(up[0], src), at(up[1], src)], 1)
    elif mode == "mono": m = at((up[0] + up[1]) / 2, src); out = np.stack([m, m], 1)
    else:
        h = heading(t, rng, s.get("speed", 1.0)); out = np.zeros((n, 2)); lpb, lpa = butter(1, 1800 / (SP / 2))
        for sp, az0 in ((0, -35), (1, 35)):
            for ear, sg in ((0, -1), (1, 1)):
                a = np.sin(np.radians(az0 - h)) * sg              # +1: speaker right beside this ear
                x = at(up[sp], src + 0.0003 * a)                   # interaural time difference
                lo = lfilter(lpb, lpa, x); sh = db(-9 * np.clip(-a, 0, 1))
                front = db(-2 * (1 - np.cos(np.radians(az0 - h))) / 2)
                out[:, ear] += db(3 * a) * front * (lo + sh * (x - lo)) * .7
        out *= db(3 * np.sin(2 * np.pi * t / 23))[:, None]          # walking nearer and farther
    if s.get("reverb", 0):
        L = int(.4 * SP); tt = np.arange(L) / SP
        for e in (0, 1):
            ir = rng.standard_normal(L) * 10 ** (-3 * tt / .35); ir[:int(.008 * SP)] = 0
            ir *= db(s["reverb"]) / np.sqrt(np.sum(ir ** 2)); wet = fftconvolve(out.mean(1), ir)[:n]
            out[:, e] += wet
    for (t0, t1) in s.get("off", []): out[(t >= t0) & (t < t1)] = 0
    return out
def talk(s, rng):
    """A conversation, 48k. Speakers overlap now and then; quiet before `talk` seconds."""
    n = int(DUR * SP); v = np.zeros((n, 2)); ends = [s.get("talk", 20.0)] * 2
    if s.get("voice") is None: return v
    clips = []
    for i in range(8):
        w = wave.open(os.path.join(DATA, "voice", f"v{i}.wav")); x = np.frombuffer(w.readframes(w.getnframes()), np.int16) / 32768
        k = np.flatnonzero(np.abs(x) > .01); x = x[k[0]:k[-1]]; clips.append(resample_poly(x / rms(x[np.abs(x) > .01]), 160, 147))
    i = 0
    while min(ends) < DUR - 1:
        c = int(np.argmin(ends)); x = clips[i % 8]; i += 1; a = int(ends[c] * SP); m = min(len(x), n - a); p = rng.uniform(.25, .75)
        r = np.zeros(int(.12 * SP)); r[0] = 1; q = np.arange(len(r)); r += (q > 200) * rng.standard_normal(len(r)) * np.exp(-q / (.03 * SP)) * .02
        y = fftconvolve(x, r)[:m]; v[a:a + m] += y[:, None] * [np.cos(p * np.pi / 2), np.sin(p * np.pi / 2)] * (1 if c == 0 else .7)
        ends[c] += len(x) / SP + rng.uniform(.3, 2.5) * (1 if c == 0 else 2.5)
    act = np.abs(v).max(1) > .02
    return v / rms(v[act])
def build(s, ref=None):
    """Returns reference, mic, clean voice (all 44.1k; ref starts PRE earlier) ."""
    rng = np.random.default_rng(s.get("seed", 1)); ref = reference() if ref is None else ref
    echo = path(ref, s, rng) if s.get("delay") is not None else np.zeros((int(DUR * SP), 2))
    lvl = rms(ref[int(PRE * SR):int((PRE + DUR) * SR)])               # echo level at volume 100 %, before `vol`
    e = rms(echo) if s.get("delay") is not None else 0
    if e: k = s.get("_k") or lvl * db(s.get("vol", -12)) / e; s["_kout"] = k; echo *= k
    el = s.setdefault("_el", lvl * db(s.get("vol", -12))) if "_k" in s else lvl * db(s.get("vol", -12))
    v = talk(s, rng); v = v * el * db(s["voice"]) if s.get("voice") is not None else v
    amb = lfilter([1], [1, -.97], rng.standard_normal((len(v), 2)), axis=0); amb *= el * db(s.get("amb", -30)) / rms(amb)
    if s.get("amb") == 0: amb *= 0
    near = v + amb
    if s.get("music"):                                                # someone else's music in the world: another part of the station, pitched down
        o = variant("asetrate=33000,aresample=48000"); near += np.resize(o, near.shape) * (el * db(s["music"]) / rms(o))
    enc = lambda x: aac(x, SP, 160, SR) if s.get("codec", True) else resample_poly(x, 147, 160, axis=0).astype(np.float32)
    pk = max(1.0, np.abs(echo + near).max())
    return ref, enc((echo + near) / pk), (resample_poly(near / pk, 147, 160, axis=0)).astype(np.float32), enc(near / pk)
