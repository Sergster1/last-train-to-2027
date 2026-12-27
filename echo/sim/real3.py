"""Real recording, canceller output against its input. Time 10 s on (after the lock)."""
from real2 import *
o = np.fromfile(os.path.join(R, "work", sys.argv[1] if len(sys.argv) > 1 else "real_out.f32"), np.float32).reshape(-1, 2)
n = min(len(r), len(t)) - 2048; y = o[2048:2048 + n]; t0 = t[:n]; L = int(round(6.4783 * SR)); a = 10 * SR
F = 4410; lv = lambda x: np.array([20 * np.log10(rms(x[i:i + F])) for i in range(a, n - F, F)]); lt, ly = lv(t0), lv(y); lr = np.array([20 * np.log10(rms(r[i - L:i - L + F])) for i in range(a, n - F, F)])
print("100 ms pieces by loudness of the instance sound:"); q = np.percentile(lt, [0, 5, 10, 20, 40, 70, 100])
for lo, hi in zip(q[:-1], q[1:]): k = (lt >= lo) & (lt <= hi); p = lambda v: 10 * np.log10(np.mean(10 ** (v[k] / 10))); print(f"  {lo:6.1f}..{hi:6.1f} dBFS: in {p(lt):6.1f} out {p(ly):6.1f} change {p(ly)-p(lt):5.1f} dB   radio {p(lr):6.1f}")
import real2
def share(x, per=10000, win=1.5):
    real2.t = x; real2.n = len(x); return fit(6.4783, win, per)
E1 = []
for nm, x in (("in", t0), ("out", y)):
    x = x.copy(); x[:a] = 0; s = share(x); e = s[..., 0].sum(1); E1.append(e); d = (s[..., 1].sum(1))
    print(nm, "radio found per band, dB below the band:", [round(float(10 * np.log10(max(p, 1e-9) / v)), 1) for p, v in zip(e, d)], "| all", round(10 * np.log10(max(e.sum(), 1e-9) / d.sum()), 1))
    z = [phat(r[(s0 * SR) - L - 8192:(s0 + 2) * SR - L + 8192].sum(1), x[s0 * SR:(s0 + 2) * SR].sum(1))[8192 - 60:8192 + 60].max() for s0 in range(10, 42, 2)]; print("   phase peak per 2 s:", np.round(z, 0))
