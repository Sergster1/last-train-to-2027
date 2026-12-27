"""What was taken out of the real recording: is it radio, or voice?  Then real voices with a simulated echo of known size."""
import real2; from real2 import *
import subprocess
def D(name):
    o = np.fromfile(os.path.join(R, "work", name), np.float32).reshape(-1, 2); n = min(len(r), len(t)) - 2048; y = o[2048:2048 + n]; x = load("test.wav")[:n]; d = x - y; a = 10 * SR; d[:a] = 0
    F = 4410; lt = np.array([rms(x[i:i + F]) for i in range(a, n - F, F)]); ld = np.array([rms(d[i:i + F]) for i in range(a, n - F, F)]); loud = lt > db(-26); q = lt < db(-39)
    real2.t = d; real2.n = n; res = []
    for per in (4, 16, 10000): s = fit(6.4783, 1.5, per).sum((0, 1)); res.append(round(100 * s[0] / s[1], 1))
    p = lambda v: round(20 * np.log10(np.sqrt(np.mean(v ** 2))), 1)
    print(name, f"taken out: {p(ld[q])} dBFS in pauses, {p(ld[loud])} dBFS under voices ({p(ld[loud]) - p(lt[loud]):.1f} dB of the voices); share of it that is radio by a plain fit (%, 3 path resolutions):", res)
for f in ("real_out.f32", "real_suppress=0.f32", "real_suppress_db=-6.f32"): D(f)
from eval import EXE, sisdr
y = np.fromfile(os.path.join(R, "work", "real_suppress=0.f32"), np.float32).reshape(-1, 2)[2048 + 10 * SR:]; ref = reference(); y48 = resample_poly(y, 160, 147, axis=0); N = int(DUR * SP); near = np.zeros((N, 2)); k = min(len(y48), N - 8 * SP); near[8 * SP:8 * SP + k] = y48[:k]
for lev in (None, -20, -10, 0):
    e = path(ref, dict(delay=6.5, seed=3, reverb=-15), np.random.default_rng(3)); e *= 0 if lev is None else rms(near[8 * SP:8 * SP + k]) * db(lev) / rms(e)
    m = aac(near + e, SP, 160, SR); m.tofile(os.path.join(R, "work", "semi.mic")); v = resample_poly(near, 147, 160, axis=0)
    for o in ([], ["suppress=0"]):
        subprocess.run([EXE, os.path.join(DATA, "ref.f32"), str(PRE), os.path.join(R, "work", "semi.mic"), os.path.join(R, "work", "semi.out"), os.path.join(R, "work", "semi.csv"), *o], check=True)
        z = np.fromfile(os.path.join(R, "work", "semi.out"), np.float32).reshape(-1, 2)[2048:]; w = slice(9 * SR, 8 * SR + int(k / SP * SR) - 4096)
        print(f"real voices, echo {lev} dB below/above them {o}: SDR {sisdr(m[w], v[w]):.1f} -> {sisdr(z[w], v[w]):.1f}")
