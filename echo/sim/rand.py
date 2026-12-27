"""Random situations: does it always find the right delay, and never a wrong one?"""
from eval import *; import eval as E
def one(i):
    g = np.random.default_rng(1000 + i); none = i % 6 == 5
    s = dict(delay=None if none else float(g.uniform(2, 30)), vol=float(g.uniform(-24, -2)), voice=float(g.uniform(-15, 10)), talk=float(g.uniform(0, 10)), pan=str(g.choice(["head", "stereo", "mono"])),
             speed=float(g.uniform(.7, 3)), seed=i, rate=[(20, 26, float(g.uniform(-5e-3, 5e-3))), (0, 20, float(g.uniform(-1e-4, 1e-4)))], jumps=[(40, float(g.uniform(-1.5, 8)))], amb=float(g.uniform(-35, -10)))
    if g.random() < .5: s["reverb"] = float(g.uniform(-18, -8))
    n = f"r{i}"; E.S[n] = s; m, y, v, c, tr = run(n)
    d = (s["delay"] or 0); bad = 0; locked = 0; tl = None; tj = None
    for r in tr:
        t = float(r["t"]); 
        if r["phase"] != "Locked": continue
        true = d + sum(k * np.clip(t - a, 0, b - a) for a, b, k in s["rate"]) + (s["jumps"][0][1] if t > 40 else 0); ok = abs(float(r["delay"]) / 1000 - true) < .02
        locked += ok; bad += not ok; tl = tl or (ok and t); tj = tj or (t > 40.3 and ok and t - 40)
    w = slice(12 * SR, 40 * SR); w2 = slice(43 * SR, 74 * SR); q = lambda w: 20 * np.log10(rms(m[w] - v[w]) / rms(y[w] - v[w]))
    return none, tl, tj, locked * .05, bad * .05, q(w), q(w2), sisdr(m[w2], v[w2]), sisdr(y[w2], v[w2]), s
if __name__ == "__main__":
    with ThreadPoolExecutor(8) as p: R = list(p.map(one, range(36)))
    for r in R:
        s = r[-1]; print(f"{'none' if r[0] else 'echo'} lock {r[1] or 0:5.2f} after jump {r[2] or 0:5.2f} right {r[3]:5.1f}s wrong {r[4]:4.1f}s | -{r[5]:4.1f} -{r[6]:4.1f} dB SDR {r[7]:5.1f} -> {r[8]:5.1f} | vol {s['vol']:.0f} voice {s['voice']:.0f} {s['pan']} rev {s.get('reverb',0):.0f} jump {s['jumps'][0][1]:.1f}")
