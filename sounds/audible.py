"""Is each cue heard over real station music at the level it is mixed? Compares them per auditory band (ERB).

For every cue: scaled to its level below the music, then in each band and 50 ms step the cue against the music. The number is
how many dB the cue rises over the music in its best band, for the music's quiet (25 %), usual (50 %) and dense (75 %) moments.
A tone is heard in noise from about -4 dB up, and is easy to hear from about +3 dB.
"""
import os
import sys
import wave

import numpy as np
from scipy.signal import butter, sosfilt, stft

HERE = os.path.dirname(os.path.abspath(__file__))
SR = 44100
BELOW = {"bell": 10, "voice": 10, "latch": 14, "thump": 13, "crackle": 17}


def erbs():
    e = np.arange(3, 38, 1.0)
    return (10 ** (e / 21.4) - 1) / 0.00437


def bands(x):
    f, _, z = stft(x, SR, nperseg=4096, noverlap=4096 - 1102, window="hann")
    p = np.abs(z) ** 2
    c = erbs()
    w = 24.7 * (4.37 * c / 1000 + 1)
    # rounded exponential filters
    g = np.abs(f[None] - c[:, None]) * 4 / w[:, None]
    return c, ((1 + g) * np.exp(-g)) @ p


hp = butter(2, 100, "high", fs=SR, output="sos")
pcm = np.fromfile(os.path.join(HERE, "..", "server", "sample.pcm"), "<i2").reshape(-1, 2) / 32768
music = pcm.mean(1)
loud = np.sqrt((sosfilt(hp, pcm, axis=0) ** 2).mean())
c, m = bands(music)
quart = np.percentile(m, [25, 50, 75], axis=1)
if __name__ == "__main__":
    d = os.path.join(HERE, "..", "assets", "sounds")
    for name in sorted(os.listdir(d)):
        w = wave.open(os.path.join(d, name))
        x = np.frombuffer(w.readframes(w.getnframes()), "<i2").reshape(-1, 2)[:, 0] / 32768
        y = np.concatenate([sosfilt(hp, x), np.zeros(SR // 5)])
        n = round(SR * 0.3)
        s = np.cumsum(np.concatenate([np.zeros(n), y ** 2]))
        e = ((s[n:] - s[:-n]).max() / n) ** 0.5
        x = x * loud * 10 ** (-BELOW[name[:-4].split("_")[0]] / 20) / e
        _, b = bands(np.concatenate([np.zeros(4096), x, np.zeros(4096)]))
        over = 10 * np.log10(b[None] / quart[:, :, None] + 1e-9)
        best = over[1].max(1)
        top = np.argsort(best)[::-1][:3]
        held = [(over[i].max(0) > -4).sum() * 25 for i in range(3)]
        print(f"{name[:-4]:<16} best {over[0].max():5.1f} {over[1].max():5.1f} {over[2].max():5.1f} dB   heard for {held[0]:4} {held[1]:4} {held[2]:4} ms   "
              + ", ".join(f"{c[i]:.0f} Hz {best[i]:+.0f}" for i in top))
