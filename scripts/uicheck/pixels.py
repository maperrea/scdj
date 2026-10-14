#!/usr/bin/env python3
"""Measure pixels of a screenshot (ImageMagick `magick` does the decoding).

Usage (run with `python3 -I`):
  pixels.py col IMG X Y0 Y1                 hex colour of each pixel Y0..Y1 (inclusive), one "y #rrggbb" per line
  pixels.py row IMG Y X0 X1                 hex colours X0..X1 (inclusive), space-separated
  pixels.py colors IMG WxH+X+Y [--top N]    colour histogram of a box, most common first
  pixels.py bbox IMG WxH+X+Y [--bg HEX]     "x0 y0 x1 y1 width height" of the non-background pixels
                                            (default background: the most common colour of the box;
                                            x1/y1 inclusive, coordinates relative to the whole image)
"""
import argparse
import re
import subprocess
import sys
from collections import Counter


def load(path):
    w, h = map(int, subprocess.check_output(["magick", "identify", "-format", "%w %h", path]).split())
    return w, h, subprocess.check_output(["magick", path, "-depth", "8", "rgb:-"])


def hexc(img, x, y):
    w, h, d = img
    if not (0 <= x < w and 0 <= y < h):
        sys.exit(f"({x},{y}) is outside the {w}x{h} image")
    i = (y * w + x) * 3
    return "#%02x%02x%02x" % tuple(d[i:i + 3])


def box(img, geom):
    m = re.fullmatch(r"(\d+)x(\d+)\+(\d+)\+(\d+)", geom)
    if not m:
        sys.exit(f"bad geometry {geom!r}, want WxH+X+Y")
    bw, bh, x0, y0 = map(int, m.groups())
    w, h, _ = img
    if bw == 0 or bh == 0:
        sys.exit(f"empty box {geom}")
    if x0 + bw > w or y0 + bh > h:
        sys.exit(f"box {geom} is outside the {w}x{h} image")
    return [(x, y, hexc(img, x, y)) for y in range(y0, y0 + bh) for x in range(x0, x0 + bw)]


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="cmd", required=True)
    p = sub.add_parser("col")
    p.add_argument("img")
    p.add_argument("x", type=int)
    p.add_argument("y0", type=int)
    p.add_argument("y1", type=int)
    p = sub.add_parser("row")
    p.add_argument("img")
    p.add_argument("y", type=int)
    p.add_argument("x0", type=int)
    p.add_argument("x1", type=int)
    p = sub.add_parser("colors")
    p.add_argument("img")
    p.add_argument("geom")
    p.add_argument("--top", type=int, default=10)
    p = sub.add_parser("bbox")
    p.add_argument("img")
    p.add_argument("geom")
    p.add_argument("--bg")
    a = ap.parse_args()

    img = load(a.img)
    if a.cmd == "col":
        for y in range(a.y0, a.y1 + 1):
            print(y, hexc(img, a.x, y))
    elif a.cmd == "row":
        print(" ".join(hexc(img, x, a.y) for x in range(a.x0, a.x1 + 1)))
    elif a.cmd == "colors":
        pts = box(img, a.geom)
        for c, n in Counter(c for _, _, c in pts).most_common(a.top):
            print(c, n)
    else:
        pts = box(img, a.geom)
        bg = a.bg.lower() if a.bg else Counter(c for _, _, c in pts).most_common(1)[0][0]
        if not bg.startswith("#"):
            bg = "#" + bg
        xs = [(x, y) for x, y, c in pts if c != bg]
        if not xs:
            print("no non-background pixels")
            return
        x0, x1 = min(x for x, _ in xs), max(x for x, _ in xs)
        y0, y1 = min(y for _, y in xs), max(y for _, y in xs)
        print(x0, y0, x1, y1, x1 - x0 + 1, y1 - y0 + 1)


main()
