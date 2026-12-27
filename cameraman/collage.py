"""Puts all portraits (and the best party shots) together:  python collage.py [title]   ->  photos/collage.jpg"""
import glob, math, os, sys
from PIL import Image, ImageDraw, ImageFont
here = os.path.dirname(os.path.abspath(__file__)); P = os.path.join(here, "..", "photos")
faces, title = sorted(glob.glob(os.path.join(P, "faces", "*.jpg"))), " ".join(sys.argv[1:]) or "Last train of 2026"
if not faces: sys.exit("no portraits yet")
cols = max(3, math.ceil(math.sqrt(len(faces) * 1.6))); rows = math.ceil(len(faces) / cols); c, g, top = 400, 18, 170
W, H = cols * (c + g) + g, rows * (c + g) + g + top
im = Image.new("RGB", (W, H), "#10142B"); d = ImageDraw.Draw(im)
font = ImageFont.truetype(os.path.join(here, "..", "design", "font.otf"), 84)
d.text((g + 8, 28), title, font=font, fill="#FFF1D7"); d.rectangle((g, top - 22, W - g, top - 14), fill="#76E2D1")
for i, f in enumerate(faces):
    n = len(faces) - rows * cols + cols if i // cols == rows - 1 else cols               # centre the last row
    x = g + (i % cols) * (c + g) + (cols - n) * (c + g) // 2; y = top + g + i // cols * (c + g)
    m = Image.new("L", (c, c), 0); ImageDraw.Draw(m).rounded_rectangle((0, 0, c - 1, c - 1), 26, fill=255)
    im.paste(Image.open(f).convert("RGB").resize((c, c), 1), (x, y), m)
im.save(os.path.join(P, "collage.jpg"), quality=93); print(len(faces), "portraits,", W, "x", H)
