#!/usr/bin/env python3
"""Draws the menu-bar icon: a filled disc with the keyhole cut out.

macOS shows a tray icon 18 pt tall and uses it as a template image (only
alpha matters, the system picks the colour), so the PNG is 36x36 -- one
pixel per pixel on a Retina screen.

    python3 scripts/icons/tray.py app/src-tauri/icons/tray.png
"""
import sys

from PIL import Image, ImageDraw

SIZE = 36  # 18 pt @2x
SS = 32  # supersampling
DISC = 32  # disc diameter: 1 pt of air on each side
HEAD = 0.34  # keyhole head diameter, of the disc
HEIGHT = 0.58  # whole keyhole, head top to stem bottom, of the disc
NECK = 0.48  # stem width where it leaves the head, of the head
FOOT = 0.80  # stem width at the bottom, of the head
DROP = 0.4  # px: the round head looks heavy, so sit a touch below centre


def draw():
    u = SS  # one icon px, in supersampled px
    big = Image.new("L", (SIZE * u, SIZE * u), 0)
    d = ImageDraw.Draw(big)
    c = SIZE / 2 * u
    r = DISC / 2 * u
    d.ellipse((c - r, c - r, c + r, c + r), fill=255)

    head = HEAD * DISC * u
    height = HEIGHT * DISC * u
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
