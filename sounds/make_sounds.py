"""Synthesises the station's own sounds (design/SOUNDS.md) into assets/sounds as 44100 Hz stereo s16.

Run: python make_sounds.py        Peaks are normalised to -3 dBFS; radio-screen sets the level while playing.
Partials that differ from the design (more upper partials for the low instruments) are listed in screen/DEVIATIONS.md.
"""
import os
import wave

import numpy as np

SR = 44100
OUT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "assets", "sounds")


def ramp(x):
    return np.sin(np.pi / 2 * np.clip(x, 0, 1)) ** 2


def tone(f, length, attack, release, partials, bend=0.0):
    t = np.arange(round(SR * length)) / SR
    phase = t + bend * (1 - np.exp(-t / 0.11)) if bend else t
    x = sum(a * np.sin(2 * np.pi * f * m * phase) * np.exp(-t / d) for m, a, d in partials)
    return x * ramp(t / attack) * ramp((length - t) / release)


def crackle(seed):
    # Around 3 kHz instead of 1.3 kHz: at 17 dB below the music the lower one was covered by it.
    rng = np.random.default_rng(seed)
    out = np.zeros(round(SR * 1.06))
    n = round(SR * 0.06)
    t = np.arange(n) / SR
    for _ in range(21):
        at, gain = round(rng.uniform(0, 0.93) * SR), rng.uniform(0.15, 1)
        g = rng.standard_normal(n)
        for _ in range(2):
            g = np.convolve(g, np.ones(5) / 5, "same")
        g -= np.convolve(g, np.ones(31) / 31, "same")
        g *= ramp(t / 0.002) * ramp((t[-1] - t) / 0.012) * np.exp(-t / 0.013)
        end = min(at + n, len(out))
        out[at:end] += gain * g[: end - at]
    return out


BUOY = (3, .021, .36, [(1, 1, 1.1), (1.014, .32, .95), (2.43, .25, .6), (3.6, .09, .24)])
BRONZE = (4, .032, .55, [(1, 1, 1.6), (1.006, .55, 1.5), (2.71, .29, .8), (4.14, .12, .42)])
GLASS = (2, .009, .25, [(1, 1, .62), (2.56, .19, .3), (3.83, .06, .16)])
CLOCK = (3.6, .016, .4, [(1, 1, 1.3), (1.19, .36, .8), (2.02, .4, .7), (2.98, .22, .48)])
# The two lowest voices carry more of their upper partials than designed: headsets give back little below 200 Hz.
TOKYO = (4, .032, .55, [(1, 1, 1.6), (1.006, .55, 1.5), (2.01, .5, 1.2), (2.71, .5, .9), (4.14, .22, .5)])
HORN = (2.4, .27, .58, [(1, 1, 4), (2, .8, 3), (3, .55, 2), (4, .28, 2), (1.018, .24, 3)])
RAIL = (1.9, .025, .3, [(1, 1, .6), (1.023, .3, .52), (2.32, .24, .39), (3.18, .11, .22)])

# name (voice_<scene key>): (frequency, instrument)
VOICES = {
    "sydney": (342, BUOY), "seattle": (284, BUOY), "tokyo": (148, TOKYO), "bangkok": (226, BRONZE),
    "singapore": (688, GLASS), "paris": (318, CLOCK), "london": (246, CLOCK), "halifax": (124, HORN),
    "nyc": (407, RAIL), "chicago": (361, RAIL),
}


def sounds():
    yield "latch", tone(1, .135, .006, .035, [(430, 1, .029), (723, .42, .022), (1141, .19, .015)])
    yield "bell", tone(1, 2.65, .014, .35, [(523, 1, .77), (526, .23, .61), (1067, .33, .46), (1479, .16, .32), (2171, .055, .17)])
    for name, (f, (length, attack, release, partials)) in VOICES.items():
        yield "voice_" + name, tone(f, length, attack, release, partials)
    for i, m in enumerate((1.0, 0.93, 1.08)):       # three distances, so volleys do not sound copied
        yield f"thump_{i}", tone(m, .76, .025, .18, [(92, 1, .18), (147, .44, .13), (208, .18, .09)], bend=.06)
    for i in range(6):
        yield f"crackle_{i}", crackle(2027 + i)


if __name__ == "__main__":
    os.makedirs(OUT, exist_ok=True)
    for name, x in sounds():
        x = x / np.abs(x).max() * 10 ** (-3 / 20)
        s = np.repeat(np.round(x * 32767).astype("<i2")[:, None], 2, axis=1)
        with wave.open(os.path.join(OUT, name + ".wav"), "wb") as w:
            w.setnchannels(2)
            w.setsampwidth(2)
            w.setframerate(SR)
            w.writeframes(s.tobytes())
        print(f"{name}: {len(x) / SR:.2f} s")
