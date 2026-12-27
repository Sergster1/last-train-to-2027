"""15 s before / after pairs for listening, same gain for both, into nye/preview/echo."""
from eval import *
OUT = os.path.join(NYE, "preview", "echo"); os.makedirs(OUT, exist_ok=True)
def wav(n, x):
    with wave.open(os.path.join(OUT, n), "wb") as w: w.setnchannels(2); w.setsampwidth(2); w.setframerate(SR); w.writeframes((np.clip(x, -1, 1) * 32767).astype(np.int16).tobytes())
for i, (n, t, name) in enumerate([("quiet_none", 5, "echo_only"), ("voice0", 24, "voices_as_loud_as_echo"), ("voice+5", 24, "voices_louder"), ("voice-15", 24, "voices_much_quieter"), ("fast_head", 24, "fast_head_turns"), ("jump", 20, "player_jumps_at_5s"), ("late_start", 24, "player_starts_at_6s"), ("quiet_none", 0, "first_15_seconds")]):
    m, y, v, c, tr = run(n, (), "w"); w = slice(t * SR, (t + 15) * SR); g = .5 / max(np.abs(m[w]).max(), .05)
    wav(f"{i+1}_{name}_before.wav", m[w] * g); wav(f"{i+1}_{name}_after.wav", y[w] * g)
    if S[n].get("voice") is not None: wav(f"{i+1}_{name}_ideal.wav", v[w] * g)
print(os.listdir(OUT))
