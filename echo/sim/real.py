"""Looks at a real recording: how much radio is in it, where, and what the best short fit could take out. Prints numbers only."""
from sim import *
R = os.path.join(HERE, "..", "real")
def load(n):
    b = ff(["-i", os.path.join(R, n), "-f", "f32le", "-ar", "44100", "-ac", "2", "-"]); return np.frombuffer(b, np.float32).reshape(-1, 2)
def phat(a, b, lo=100, hi=5500):
    """Peaks of a(t) = b(t - lag). Returns z over lags."""
    n = len(a) + len(b); n = 1 << int(np.ceil(np.log2(n))); A = np.fft.rfft(a, n); B = np.fft.rfft(b, n); C = A * B.conj(); f = np.fft.rfftfreq(n, 1 / SR)
    C /= np.abs(C) + 1e-12; C[(f < lo) | (f > hi)] = 0; c = np.fft.irfft(C, n); return c / c.std()
if __name__ == "__main__":
    r, t = load("radio.wav"), load("test.wav"); n = min(len(r), len(t)); r, t = r[:n], t[:n]
    print("len", n / SR, "rms dB radio", 20*np.log10(rms(r)), "test", 20*np.log10(rms(t)), "L/R test", [round(20*np.log10(rms(t[:, c])), 1) for c in (0, 1)], "L/R radio", [round(20*np.log10(rms(r[:, c])), 1) for c in (0, 1)])
    for nm, a, b in (("test vs radio", t, r), ("radio vs test", r, t), ("test vs test", t, t), ("radio vs radio", r, r)):
        z = phat(a.sum(1), b.sum(1)); m = z[:SR * 40].copy(); m[:20] = 0 if nm.split()[0] == nm.split()[2] else m[:20]; o = []
        for _ in range(6): i = int(np.argmax(m)); o.append((round(i / SR, 4), round(float(m[i]), 1))); m[max(0, i - 300):i + 300] = 0
        print(nm, o)
    # short pieces: strongest place within 6.3..6.7 s
    print("t   testdB radio(t-6.478)dB  lag(ms)  z   z@others")
    for s in np.arange(7, n / SR - 1, 1.0):
        a = t[int(s * SR):int((s + 1) * SR)].sum(1); b0 = int((s - 6.478) * SR) - 8192; b = r[max(b0, 0):b0 + SR + 16384].sum(1); z = phat(b, a)[:16384]; i = int(np.argmax(z)); print(f"{s:4.0f} {20*np.log10(rms(a/2)):6.1f} {20*np.log10(rms(b/2)):6.1f}  {(6.478*SR + 8192 - i)/SR*1000:8.2f} {z[i]:5.1f}")
