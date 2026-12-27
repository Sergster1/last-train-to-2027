"""Echo in, echo left (dB) per 0.25 s:  python resid.py scenario t0 t1 [opts]"""
from eval import *
n, a, b = sys.argv[1], float(sys.argv[2]), float(sys.argv[3]); m, y, v, c, tr = run(n, sys.argv[4:], "r")
for t in np.arange(a, b, .25):
    w = slice(int(t * SR), int((t + .25) * SR)); q = [r for r in tr if float(r["t"]) <= t + .26][-1]
    print(f"{t:6.2f} in {20*np.log10(rms(m[w]-v[w])):6.1f} left {20*np.log10(rms(y[w]-v[w])):6.1f} voice {20*np.log10(rms(v[w])):6.1f}  {q['phase'][:1]} {q['delay']} conf {q['conf']} ppm {q['ppm']} gain {q['gain']}")
