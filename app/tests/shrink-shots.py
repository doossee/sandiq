"""Turns the README screenshots (PNG, 2x) into WebP: about a tenth of the size,
no visible loss on text. Usage: python3 tests/shrink-shots.py ../docs/screenshots"""
import pathlib
import sys

from PIL import Image

folder = pathlib.Path(sys.argv[1] if len(sys.argv) > 1 else "../docs/screenshots")
for png in sorted(folder.glob("*.png")):
    webp = png.with_suffix(".webp")
    Image.open(png).save(webp, "WEBP", quality=90, method=6)
    print(f"{webp.name}: {png.stat().st_size // 1024} KB → {webp.stat().st_size // 1024} KB")
    png.unlink()
