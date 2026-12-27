"""Best short-time fit of radio at a fixed lag to the instance sound: per band, how much of test.wav it explains (dB below test), corrected for chance."""
from real import *
from scipy.signal import stft
r, t = load("radio.wav"), load("test.wav"); n = min(len(r), len(t))
def spec(x): return np.stack([stft(x[:, c], SR, nperseg=2048, noverlap=1536)[2] for c in (0, 1)])
B = [(60, 200), (200, 500), (500, 1200), (1200, 2500), (2500, 5000), (5000, 9000), (9000, 15000)]; f = np.fft.rfftfreq(2048, 1 / SR)
def fit(lag, win=1.0, per=1):
    """per: bins that share one 2x2 path matrix. Unbiased explained share by leave-out: fit on even groups of frames, test on odd ones."""
    L = int(round(lag * SR)); T, X = spec(t[max(L, 0):n]), spec(r[max(-L, 0):n - max(L, 0)] if L >= 0 else r[-L:n]); m = min(T.shape[2], X.shape[2]); W = int(win * SR / 512); out = np.zeros((len(B), m // W, 2))
    for bi, (lo, hi) in enumerate(B):
        ks = np.flatnonzero((f >= lo) & (f < hi))
        for w in range(m // W):
            for g in range(0, len(ks), per):
                k = ks[g:g + per]; x = X[:, k][:, :, w * W:(w + 1) * W]; y = T[:, k][:, :, w * W:(w + 1) * W]; q = np.arange(W) // 8 % 2
                for tr in (0, 1):
                    a, b = x[:, :, q == tr].reshape(2, -1), y[:, :, q == tr].reshape(2, -1); H = b @ a.conj().T @ np.linalg.inv(a @ a.conj().T + 1e-3 * np.trace(a @ a.conj().T).real * np.eye(2))
                    c, d = x[:, :, q != tr].reshape(2, -1), y[:, :, q != tr].reshape(2, -1); p = H @ c
                    out[bi, w, 0] += 2 * np.sum(p.conj() * d).real - np.sum(np.abs(p) ** 2); out[bi, w, 1] += np.sum(np.abs(d) ** 2)
    return out
if __name__ == "__main__":
    for lag in (6.4783, 3.0, 0.0):
        for per in (8, 10000):
            o = fit(lag, 1.5, per); s = o.sum(1); print(f"lag {lag} bins per path {per}: explained % per band", [round(100 * a / b, 1) for a, b in s], "all", round(100 * o[..., 0].sum() / o[..., 1].sum(), 2))
