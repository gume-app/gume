#!/usr/bin/env python3
"""Draws the store's icon and feature graphics from the app's own launcher icon.

    store/art.py                      # the name in gradle.properties
    store/art.py --name "Outro Nome"  # another name, to see how it looks

Reads res/drawable/ic_launcher_*.xml, so a new icon only has to be drawn there.
Needs Pillow and ImageMagick (with its SVG reader).
"""
import argparse
import io
import re
import subprocess
import xml.etree.ElementTree as ET
from pathlib import Path

from PIL import Image, ImageDraw, ImageFont

ANDROID = Path(__file__).resolve().parent.parent
RES = ANDROID / "app/src/main/res"
NS = "{http://schemas.android.com/apk/res/android}"
# Drawn this much larger and then shrunk, for smooth edges.
FINE = 2
TAGLINES = {"pt-BR": "Corte, legende e finalize no celular", "en-US": "Cut, caption and finish on your phone"}


def app_name():
    """The one place the app is named, written as Java properties are."""
    text = (ANDROID / "gradle.properties").read_text(encoding="utf-8")
    found = re.search(r"^opencutAppName\s*=\s*(.+?)\s*$", text, re.M)
    if not found:
        raise SystemExit("no opencutAppName in gradle.properties: pass --name")
    return re.sub(r"\\u([0-9a-fA-F]{4})", lambda code: chr(int(code[1], 16)), found[1])


def rgb(color):
    digits = color.lstrip("#")[-6:]
    return tuple(int(digits[at:at + 2], 16) for at in (0, 2, 4))


def gradient(size, colors):
    """From the top left corner to the bottom right one, through the middle."""
    width, height = size
    # Drawn small: it has no detail to lose.
    small = Image.new("RGB", (128, 128))
    for y in range(128):
        for x in range(128):
            at = (x + y) / 254 * 2
            a, b = (colors[0], colors[1]) if at < 1 else (colors[1], colors[2])
            part = at if at < 1 else at - 1
            small.putpixel((x, y), tuple(round(p + (q - p) * part) for p, q in zip(a, b)))
    return small.resize((width, height), Image.Resampling.BICUBIC)


def background_colors():
    shape = ET.parse(RES / "drawable/ic_launcher_background.xml").getroot().find("gradient")
    if shape is None or shape.get(NS + "angle") != "315":
        raise SystemExit("ic_launcher_background.xml is no longer a 315 degree gradient: teach art.py the new one")
    return [rgb(shape.get(NS + part)) for part in ("startColor", "centerColor", "endColor")]


def mark(size):
    """The launcher's foreground, on nothing. `size` is the whole 108dp canvas."""
    vector = ET.parse(RES / "drawable/ic_launcher_foreground.xml").getroot()

    def svg(node):
        if node.tag == "path":
            return f'<path fill="{node.get(NS + "fillColor")}" d="{node.get(NS + "pathData")}"/>'
        inside = "".join(svg(child) for child in node)
        if node.tag != "group":
            return inside
        number = lambda name, default: float(node.get(NS + name, default))
        move = f'translate({number("translateX", 0)} {number("translateY", 0)})'
        scale = f'scale({number("scaleX", 1)} {number("scaleY", 1)})'
        return f'<g transform="{move} {scale}">{inside}</g>'

    view = f'{vector.get(NS + "viewportWidth")} {vector.get(NS + "viewportHeight")}'
    drawing = f'<svg xmlns="http://www.w3.org/2000/svg" width="{size}" height="{size}" viewBox="0 0 {view}">{svg(vector)}</svg>'
    png = subprocess.run(["magick", "-background", "none", "svg:-", "png32:-"], input=drawing.encode(), capture_output=True, check=True)
    return Image.open(io.BytesIO(png.stdout)).convert("RGBA").resize((size, size), Image.Resampling.LANCZOS)


def icon():
    """What phones show of the adaptive icon: the middle 72 of its 108dp. Square: Play rounds it."""
    whole = 512 * 108 // 72
    canvas = gradient((whole, whole), background_colors()).convert("RGBA")
    canvas.alpha_composite(mark(whole))
    edge = (whole - 512) // 2
    return canvas.crop((edge, edge, edge + 512, edge + 512))


def feature(name, tagline):
    """The name over an editing timeline. The icon stays out of it: Play shows it beside this."""
    width, height = 1024 * FINE, 500 * FINE
    canvas = gradient((width, height), background_colors()).convert("RGBA")
    over = Image.new("RGBA", canvas.size)
    draw = ImageDraw.Draw(over)
    ink = (28, 24, 38, 255)

    def bar(left, right, top, tall, color):
        box = [edge * FINE for edge in (left, top, right, top + tall)]
        draw.rounded_rectangle(box, 12 * FINE, fill=color)

    # Clips: captions, video and sound. They run off the sides, where Play may cut.
    for left, right in ((-20, 150), (166, 372), (388, 560), (576, 846), (862, 1050)):
        bar(left, right, 306, 26, (250, 214, 110, 235))
    for left, right in ((-20, 268), (276, 640), (648, 1050)):
        bar(left, right, 342, 74, (124, 92, 214, 235))
    bar(-20, 1050, 426, 40, (38, 150, 160, 235))
    # Its waveform, the same at every run.
    for step in range(128):
        tall = 5 + (step * 37 % 23) * (1 + step % 5) / 5
        x = (4 + step * 8) * FINE
        draw.line([x, (446 - tall / 2) * FINE, x, (446 + tall / 2) * FINE], (225, 248, 246, 255), 3 * FINE)
    # The playhead.
    draw.line([512 * FINE, 292 * FINE, 512 * FINE, 480 * FINE], ink, 4 * FINE)
    draw.ellipse([503 * FINE, 283 * FINE, 521 * FINE, 301 * FINE], fill=ink)
    canvas.alpha_composite(over)

    draw = ImageDraw.Draw(canvas)

    def line(text, weight, size, middle):
        # Smaller until it keeps clear of the sides.
        while True:
            font = ImageFont.truetype(str(RES / f"font/inter_{weight}.ttf"), size * FINE)
            if draw.textlength(text, font) <= 760 * FINE:
                break
            size -= 2
        draw.text((width / 2, middle * FINE), text, ink, font, anchor="mm")

    line(name, "bold", 104, 132)
    line(tagline, "medium", 36, 222)
    return canvas.convert("RGB").resize((1024, 500), Image.Resampling.LANCZOS)


def main():
    options = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    options.add_argument("--name", help="the app's name; by default the one in gradle.properties")
    options.add_argument("--out", type=Path, default=Path(__file__).resolve().parent / "art")
    chosen = options.parse_args()
    name = chosen.name or app_name()
    chosen.out.mkdir(parents=True, exist_ok=True)
    pictures = {"icon-512.png": icon()}
    for language, tagline in TAGLINES.items():
        pictures[f"feature-1024x500-{language}.png"] = feature(name, tagline)
    for file, picture in pictures.items():
        picture.save(chosen.out / file, optimize=True)
        print(f"{chosen.out / file}: {picture.size[0]}x{picture.size[1]} {picture.mode}, {(chosen.out / file).stat().st_size // 1024} KB")


if __name__ == "__main__":
    main()
