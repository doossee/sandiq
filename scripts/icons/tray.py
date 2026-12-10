#!/usr/bin/env python3
"""Draws the menu-bar icon: a filled rounded square with the keyhole cut out.

macOS shows a tray icon 18 pt tall and uses it as a template image (only
alpha matters, the system picks the colour), so the PNG is 36x36 -- one
pixel per pixel on a Retina screen.

    python3 scripts/icons/tray.py app/src-tauri/icons/tray.png
"""
import sys

from PIL import Image, ImageDraw

SIZE = 36  # 18 pt @2x
SS = 32  # supersampling
SIDE = 30  # even, so the edges land on whole pixels; a square looks bigger than a disc
RADIUS = 7  # corner radius, px
HEAD = 0.36  # keyhole head diameter, of the side
HEIGHT = 0.62  # whole keyhole, head top to stem bottom, of the side
NECK = 0.48  # stem width where it leaves the head, of the head
FOOT = 0.80  # stem width at the bottom, of the head
DROP = 0.4  # px: the round head looks heavy, so sit a touch below centre


def draw():
    u = SS  # one icon px, in supersampled px
    big = Image.new("L", (SIZE * u, SIZE * u), 0)
    d = ImageDraw.Draw(big)
    c = SIZE / 2 * u
    r = SIDE / 2 * u
    d.rounded_rectangle((c - r, c - r, c + r, c + r), radius=RADIUS * u, fill=255)

    head = HEAD * SIDE * u
    height = HEIGHT * SIDE * u
    top = c - height / 2 + DROP * u
    hc = top + head / 2  # head centre
    bottom = top + height
    neck, foot = NECK * head / 2, FOOT * head / 2
    d.ellipse((c - head / 2, top, c + head / 2, top + head), fill=0)
    d.polygon(
        [(c - neck, hc), (c + neck, hc), (c + foot, bottom), (c - foot, bottom)],
        fill=0,
    )

    alpha = big.resize((SIZE, SIZE), Image.LANCZOS)
    out = Image.new("RGBA", (SIZE, SIZE), (0, 0, 0, 0))
    out.putalpha(alpha)
    return out


if __name__ == "__main__":
    draw().save(sys.argv[1] if len(sys.argv) > 1 else "tray.png", optimize=True)
