#!/usr/bin/env python3
"""Regenerate every app icon from assets/app-icon/wordcraft.svg (the Gradespace Write icon).

  python3 scripts/gs-icons.py /path/to/render.py

Needs Pillow, Chrome (through the given render.py, which renders HTML to a PNG of an exact size)
and, for the .icns, macOS's iconutil. The outputs are committed, so builds never need these tools.
File names keep upstream's (wordcraft.*), because build scripts and packaging look for them.
"""
import pathlib, shutil, subprocess, sys, tempfile
from PIL import Image

ROOT = pathlib.Path(__file__).resolve().parent.parent
DIR = ROOT / "assets" / "app-icon"
ID = "ai.storyteller.wordcraft"
render_py = sys.argv[1]
svg = (DIR / "wordcraft.svg").read_text()
# macOS icons sit on Apple's grid: an 824/1024 body with a transparent margin.
mac_svg = svg.replace('viewBox="0 0 512 512"', 'viewBox="-62.136 -62.136 636.272 636.272"')
assert mac_svg != svg

def render(source, out):
    with tempfile.TemporaryDirectory() as tmp:
        html = pathlib.Path(tmp) / "icon.html"
        # Only the first match: the <svg> element's own size, not the tile's rectangle.
        html.write_text("<!doctype html><html><body style='margin:0;background:transparent'>"
                        + source.replace('width="512" height="512"', 'width="1024" height="1024"', 1) + "</body></html>")
        subprocess.run([sys.executable, render_py, str(html), "-o", str(out), "--size", "1024x1024", "--transparent"],
                       check=True, stdout=subprocess.DEVNULL)
    return Image.open(out).convert("RGBA")

with tempfile.TemporaryDirectory() as tmp:
    tmp = pathlib.Path(tmp)
    tile = render(svg, tmp / "tile.png")
    mac = render(mac_svg, tmp / "mac.png")
    size = lambda im, s: im.resize((s, s), Image.LANCZOS)
    tile.save(DIR / "wordcraft-1024.png")
    size(mac, 512).save(DIR / "wordcraft-macos-512.png")
    for s in (16, 24, 32, 48, 64, 128, 256, 512):
        d = DIR / "hicolor" / f"{s}x{s}" / "apps"
        d.mkdir(parents=True, exist_ok=True)
        size(tile, s).save(d / f"{ID}.png")
    shutil.copy(DIR / "wordcraft.svg", DIR / "hicolor" / "scalable" / "apps" / f"{ID}.svg")
    tile.save(DIR / "wordcraft.ico", sizes=[(s, s) for s in (16, 20, 24, 32, 40, 48, 64, 128, 256)])
    iconset = tmp / "wordcraft.iconset"
    iconset.mkdir()
    for s in (16, 32, 128, 256, 512):
        size(mac, s).save(iconset / f"icon_{s}x{s}.png")
        size(mac, s * 2).save(iconset / f"icon_{s}x{s}@2x.png")
    subprocess.run(["iconutil", "-c", "icns", "-o", str(DIR / "wordcraft.icns"), str(iconset)], check=True)
    # There is no separate Nightly channel: its files carry the same icon.
    shutil.copy(DIR / "wordcraft-1024.png", DIR / "wordcraft-nightly-1024.png")
    shutil.copy(DIR / "wordcraft.icns", DIR / "wordcraft-nightly.icns")
    shutil.copy(DIR / "wordcraft.ico", DIR / "wordcraft-nightly.ico")
    size(tile, 256).save(DIR / "wordcraft-nightly.png")
print("icons written to", DIR)
