"""Builds assets/layers from the art director's script (design/make_layers.py), with smooth edges.

The script draws without antialiasing. Here its drawing calls run at four times the size and are averaged down, so
towers, hills and spires have clean edges on a large screen. Skies, shade, halo and club are taken as they are; the
moons are redrawn with the same bands. Run: python build_layers.py
"""
import math
import os
import shutil
import tempfile

import numpy as np
from PIL import Image, ImageDraw

HERE = os.path.dirname(os.path.abspath(__file__))
DESIGN = os.path.join(HERE, "..", "design")
OUT = os.path.join(HERE, "layers")
S = 4
AS_IS = ["night", "dawn", "shade", "halo", "club"]


class Big:
    """ImageDraw that draws every shape S times larger. Inclusive end pixels cover their whole pixel."""

    def __init__(self, im):
        self.im, self.d = im, ImageDraw.Draw(im.big)

    @staticmethod
    def box(b):
        x0, y0, x1, y1 = np.array(b, float).reshape(-1)
        return x0 * S, y0 * S, (x1 + 1) * S - 1, (y1 + 1) * S - 1

    @staticmethod
    def pts(p):
        a = np.array(p, float).reshape(-1, 2) * S + (S - 1) / 2
        return [tuple(q) for q in a]

    def rectangle(self, b, fill=None):
        x0, y0, x1, y1 = self.box(b)
        if x1 >= x0 and y1 >= y0:
            self.d.rectangle((x0, y0, x1, y1), fill)

    def rounded_rectangle(self, b, radius, fill=None):
        self.d.rounded_rectangle(self.box(b), radius * S, fill)

    def ellipse(self, b, fill=None, outline=None, width=1):
        self.d.ellipse(self.box(b), fill, outline, width * S)

    def arc(self, b, a0, a1, fill=None, width=1):
        self.d.arc(self.box(b), a0, a1, fill, width * S)

    def polygon(self, p, fill=None):
        # PIL fills up to and including the outline; at this size that takes a line one original pixel wide.
        q = self.pts(p)
        self.d.polygon(q, fill)
        self.d.line(q + q[:2], fill, S)

    def line(self, p, fill=None, width=1):
        q = self.pts(p)
        self.d.line(q, fill, max(width, 1) * S, joint="curve" if width > 1 else None)
        if width > 2:                                   # round joints
            r = width * S / 2
            for x, y in q[1:-1]:
                self.d.ellipse((x - r, y - r, x + r, y + r), fill)


class Picture:
    def __init__(self, mode, size, *_):
        self.size = size
        self.big = Image.new(mode, (size[0] * S, size[1] * S))

    def save(self, path):
        # Average with premultiplied alpha, so edges keep their colour.
        a = np.asarray(self.big, float)
        a = a.reshape(self.size[1], S, self.size[0], S, 4)
        al = a[..., 3:4]
        rgb = (a[..., :3] * al).sum((1, 3)) / np.maximum(al.sum((1, 3)), 1)
        out = np.concatenate([rgb, al.mean((1, 3))], -1)
        Image.fromarray(np.round(out).astype("uint8"), "RGBA").save(path)


def moon(bands):
    n = 282
    y, x = (np.mgrid[0:n * S, 0:n * S] + .5) / S
    row = np.floor(y)
    out = np.zeros((n * S, n * S, 4))
    edges = [0, 118, 171, 211, n]
    for c, a, b in zip(bands, edges, edges[1:]):
        out[(row >= a) & (row < b), :3] = [int(c[i:i + 2], 16) for i in (1, 3, 5)]
    out[..., 3] = 255 * (np.hypot(x - n / 2, y - n / 2) < n / 2)
    al = out[..., 3].reshape(n, S, n, S).mean((1, 3))
    rgb = out[::S, ::S, :3]
    return Image.fromarray(np.round(np.dstack([rgb, al])).astype("uint8"), "RGBA")


def main():
    os.makedirs(OUT, exist_ok=True)
    src = open(os.path.join(DESIGN, "make_layers.py"), encoding="utf-8-sig").read()
    src = src.replace("from PIL import Image,ImageDraw", "")
    with tempfile.TemporaryDirectory() as tmp:
        os.chdir(tmp)
        env = {"Image": type("I", (), {"new": staticmethod(Picture)}), "ImageDraw": type("D", (), {"Draw": staticmethod(Big)})}
        exec(compile(src, "make_layers.py", "exec"), env)
        for f in os.listdir("layers"):
            if f[:-4] not in AS_IS and "moon" not in f and f not in ("spark.png",):
                shutil.copy(os.path.join("layers", f), OUT)
        os.chdir(HERE)
    for n in AS_IS:
        shutil.copy(os.path.join(DESIGN, "layers", n + ".png"), OUT)
    moon(["#ffe0a3", "#ffbb80", "#ff946c", "#f46a68"]).save(os.path.join(OUT, "night_moon.png"))
    moon(["#fff4c6", "#ffedaf", "#ffdb98", "#ffc28a"]).save(os.path.join(OUT, "dawn_moon.png"))
    for f in sorted(os.listdir(OUT)):
        a = np.asarray(Image.open(os.path.join(OUT, f)).convert("RGBA"), float)
        b = np.asarray(Image.open(os.path.join(DESIGN, "layers", f)).convert("RGBA"), float)
        print(f"{f:22} {a.shape == b.shape}  mean difference {np.abs(a - b).mean():.2f}")


if __name__ == "__main__":
    main()
