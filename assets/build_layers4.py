"""Builds the land of the journey (design/make_layers4.py) with smooth edges, the way build_layers.py does for the rest.

Writes assets/layers/land_*.png. land_place_*.png are the landmarks of design/make_layers.py on a wider canvas: there the
ground, a palm and a mountain are cut at the right edge, which shows when they pass. Two differences from the approved art, both asked for in the review:
the northern lights are not part of the picture (journey.rs draws them behind the moon), and the landmarks are not
stored in many sizes (journey.rs makes every size from place_*.png). Run: python -B build_layers4.py
"""
import os
import sys
import tempfile
from pathlib import Path

HERE = os.path.dirname(os.path.abspath(__file__))
sys.dont_write_bytecode = True
sys.path.insert(0, HERE)
from build_layers import Big, Picture  # noqa: E402

for d in (os.path.join(HERE, "..", "design"), os.path.join(HERE, "..", "..", "design")):
    if os.path.exists(os.path.join(d, "make_layers4.py")):
        DESIGN = os.path.abspath(d)
OUT = os.path.join(HERE, "layers")

AURORA = """    if k=='ice':
     for a in range(x-240,x+240,4):
      u=int(241+25*math.sin(a*math.pi/160));b(a,u,4,58,(98,225,200,105));b(a,u+52,4,6,mint)
"""
PAGES = " for key in sorted(set(s['scene'] for s in stops)):"


GROUND = " poly((0,300),(105,280),(270,257),(420,271),(420,300))\n"
WIDE = 560


def places():
    src = open(os.path.join(DESIGN, "make_layers.py"), encoding="utf-8-sig").read().replace("\r\n", "\n")
    assert GROUND in src and " new(420,300)\n" in src
    src = src.replace("from PIL import Image,ImageDraw", "").replace(" new(420,300)\n", f" new({WIDE},300)\n")
    src = src.replace(GROUND, GROUND + f" poly((419,271),(470,281),({WIDE - 1},300),(419,300))\n")
    with tempfile.TemporaryDirectory() as tmp:
        os.chdir(tmp)
        env = {"Image": type("I", (), {"new": staticmethod(Picture)}), "ImageDraw": type("D", (), {"Draw": staticmethod(Big)})}
        exec(compile(src, "make_layers.py", "exec"), env)
        for f in sorted(Path("layers").glob("place_*.png")):
            (Path(OUT) / ("land_" + f.name)).write_bytes(f.read_bytes())
            print("land_" + f.name)
        os.chdir(HERE)


def main():
    src = open(os.path.join(DESIGN, "make_layers4.py"), encoding="utf-8-sig").read().replace("\r\n", "\n")
    assert AURORA in src and PAGES in src
    src = src.replace(AURORA, "").split(PAGES)[0]
    with tempfile.TemporaryDirectory() as tmp:
        src = src.replace("Path('layers4')", "Path(TMP)")
        os.chdir(DESIGN)
        sys.path.insert(0, DESIGN)
        env = {"TMP": tmp}
        head, body = src.split("from pathlib import Path", 1)
        exec(compile(head + "from pathlib import Path", "head", "exec"), env)
        env["Image"] = type("I", (), {"new": staticmethod(Picture)})
        env["ImageDraw"] = type("D", (), {"Draw": staticmethod(Big)})
        exec(compile(body, "make_layers4.py", "exec"), env)
        env["generate"]()
        for f in sorted(Path(tmp).glob("*.png")):
            (Path(OUT) / ("land_" + f.name)).write_bytes(f.read_bytes())
            print("land_" + f.name)
        os.chdir(HERE)
    places()


if __name__ == "__main__":
    main()
