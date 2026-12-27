"""How late VRChat shows the stream: films the clock on the video screen in the world and compares it with the server's time."""
import cameraman, numpy as np, os, subprocess, sys, time, json
from PIL import Image, ImageDraw
OUT = os.environ["TEMP"]; S = ["ssh", "-i", os.path.expanduser("~/.ssh/id_ed25519"), "-o", "IdentitiesOnly=yes", "-o", "BatchMode=yes", "you@your-server"]
# server clock minus PC clock, from the quickest of 12 round trips over one connection
p = subprocess.Popen(S + ["while read x; do date +%s.%N; done"], stdin=subprocess.PIPE, stdout=subprocess.PIPE, bufsize=0); best = (9, 0)
for i in range(13):
    a = time.time(); p.stdin.write(b"\n"); v = float(p.stdout.readline()); b = time.time()
    if i: best = min(best, (b - a, v - (a + b) / 2))
p.stdin.close(); off = best[1]; print(f"server - PC clock {off:+.3f} s, round trip {best[0]*1000:.0f} ms")
d = cameraman.Director(); d.find()
me = np.array(eval(open("me.txt").read())); at = me + [0, .45, 0] + cameraman.direction(-4, 162.5) * 1.6; look = cameraman.direction(4.7, 147.9)
d.fly([(at, at + look * 3)] * 7, 150, 150, 24); time.sleep(.8); d.c.see(1280).save(os.path.join(OUT, "clock0.jpg")); shots = []
end = time.time() + 11
while time.time() < end: a = time.time(); im = d.c.see(1280); shots.append(((a + time.time()) / 2, im))
print(len(shots), "pictures,", round(11000 / len(shots)), "ms apart"); d.c.save()
import pickle; pickle.dump((off, [(t, np.asarray(i.convert("L"))[180:540, 320:960]) for t, i in shots]), open(os.path.join(OUT, "clock.pkl"), "wb"))
