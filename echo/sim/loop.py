"""Closed loop: our output goes into the broadcast, which comes back through the player. Solved by repeating the run until the first
n * delay seconds no longer change (each pass makes one more delay period exact), with the real codecs in every pass."""
from eval import *
def loop(name, s, mix, opts=(), passes=None):
    radio = reference(); ref = radio.copy(); r0 = path(ref, s, np.random.default_rng(s.get("seed", 1))); a = int(PRE * SR); b = int((PRE + DUR) * SR)
    s = dict(s); s["_k"] = rms(radio[a:b]) * db(s["vol"]) / rms(r0); s["_el"] = rms(radio[a:b]) * db(s["vol"])
    f = os.path.join(DATA, "loop_" + name); prev = None
    for i in range(passes or int(np.ceil(DUR / s["delay"])) + 1):
        _, m, v, c = build(s, ref); ref.astype(np.float32).tofile(f + ".ref"); m.tofile(f + ".mic")
        subprocess.run([EXE, f + ".ref", str(PRE), f + ".mic", f + ".out", f + ".csv", *opts], check=True)
        y = np.fromfile(f + ".out", np.float32).reshape(-1, 2); ch = rms(y - prev) if prev is not None else 0; prev = y
        ref = radio.copy(); ref[a:a + len(y)] += mix * y
    n = len(y) - LAT; m, y, v = m[:n], y[LAT:], v[:n]; out = f"{name}: last pass changed {20*np.log10(ch+1e-9):.0f} dBFS; broadcast peak {np.abs(ref).max():.2f};"
    for t in range(0, 75, 15):
        w = slice(int(max(t, 3) * SR), int((t + 15) * SR)); out += f" [{t}s] echo {20*np.log10(rms(m[w]-v[w])):.1f} -> {20*np.log10(rms(y[w]-v[w])):.1f}"
    print(out, flush=True)
    return m, y, v
if __name__ == "__main__":
    base = dict(delay=9.0, vol=-3, voice=0, amb=-30)
    J = [("cancel_gain1", base, 1.0, ()), ("cancel_jumps", {**base, "jumps": [(25, 2.0), (50, -3.0)], "vol": -1}, 1.0, ()), ("gain2_loud", {**base, "vol": -1, "voice": 3}, 1.6, ())]
    with ThreadPoolExecutor(3) as p: list(p.map(lambda j: loop(*j), J))
