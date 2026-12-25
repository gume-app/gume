#!/usr/bin/env python3
"""Draws the store's icon and feature graphics from the app's own launcher icon.

    store/art.py                      # the name in gradle.properties
    store/art.py --name "Outro Nome"  # another name, to see how it looks

Reads res/drawable/ic_launcher_*.xml, so a new icon only has to be drawn there.
Needs Pillow.
"""
import argparse
import math
import re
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
    found = re.search(r"^gumeAppName\s*=\s*(.+?)\s*$", text, re.M)
    if not found:
        raise SystemExit("no gumeAppName in gradle.properties: pass --name")
    return re.sub(r"\\u([0-9a-fA-F]{4})", lambda code: chr(int(code[1], 16)), found[1])


def rgb(color):
    digits = color.lstrip("#")[-6:]
    return tuple(int(digits[at:at + 2], 16) for at in (0, 2, 4))


def background(size):
    """The launcher's: a colour over all, then a glow from each corner of what phones show of it."""
    vector = ET.parse(RES / "drawable/ic_launcher_background.xml").getroot()
    view = float(vector.get(NS + "viewportWidth"))
    glows = [glow.attrib for glow in vector.iter("gradient")]
    base = next(path.get(NS + "fillColor") for path in vector.iter("path") if path.get(NS + "fillColor"))
    if not glows or any(glow[NS + "type"] != "radial" for glow in glows):
        raise SystemExit("ic_launcher_background.xml is no longer made of radial gradients: teach art.py the new one")
    # Drawn small: it has no detail to lose.
    small = Image.new("RGB", (128, 128))
    for y in range(128):
        for x in range(128):
            # The middle two thirds, stretched over the picture.
            at = [view / 6 + (part + 0.5) / 128 * view * 2 / 3 for part in (x, y)]
            color = rgb(base)
            for glow in glows:
                away = math.dist(at, [float(glow[NS + "centerX"]), float(glow[NS + "centerY"])])
                part = min(away / float(glow[NS + "gradientRadius"]), 1)
                here = [p + (q - p) * part for p, q in zip(rgb(glow[NS + "startColor"]), rgb(glow[NS + "endColor"]))]
                color = [under * part + over * (1 - part) for under, over in zip(color, here)]
            small.putpixel((x, y), tuple(round(part) for part in color))
    return small.resize(size, Image.Resampling.BICUBIC)


def mark(size):
    """The launcher's foreground, on nothing. `size` is the whole 108dp canvas."""
    vector = ET.parse(RES / "drawable/ic_launcher_foreground.xml").getroot()
    group, path = vector.find("group"), vector.find("group/path")
    steps = re.findall(r"([A-Z])([^A-Z]*)", path.get(NS + "pathData"))
    if any(step not in "MLHVZ" for step, _ in steps):
        raise SystemExit("ic_launcher_foreground.xml has curves now: teach art.py to draw them")
    x = y = 0.0
    points = []
    for step, text in steps:
        numbers = [float(number) for number in text.split()]
        if step == "Z":
            continue
        x, y = {"H": lambda: (numbers[0], y), "V": lambda: (x, numbers[0])}.get(step, lambda: numbers)()
        points.append((x, y))
    fine = size * 4 / float(vector.get(NS + "viewportWidth"))
    place = lambda at, axis: (at * float(group.get(NS + "scale" + axis)) + float(group.get(NS + "translate" + axis))) * fine
    canvas = Image.new("L", (size * 4, size * 4))
    ImageDraw.Draw(canvas).polygon([(place(x, "X"), place(y, "Y")) for x, y in points], fill=255)
    drawn = Image.new("RGBA", (size, size), (*rgb(path.get(NS + "fillColor")), 0))
    drawn.putalpha(canvas.resize((size, size), Image.Resampling.LANCZOS))
    return drawn


def icon():
    """What phones show of the adaptive icon: the middle 72 of its 108dp. Square: Play rounds it."""
    whole = 512 * 108 // 72
    edge = (whole - 512) // 2
    canvas = background((512, 512)).convert("RGBA")
    canvas.alpha_composite(mark(whole).crop((edge, edge, edge + 512, edge + 512)))
    return canvas


def feature(name, tagline):
    """The name over an editing timeline. The icon stays out of it: Play shows it beside this."""
    width, height = 1024 * FINE, 500 * FINE
    canvas = background((width, height)).convert("RGBA")
    over = Image.new("RGBA", canvas.size)
    draw = ImageDraw.Draw(over)
    ink, light = (23, 17, 14, 255), (255, 255, 255, 255)

    def bar(left, right, top, tall, color):
        box = [edge * FINE for edge in (left, top, right, top + tall)]
        draw.rounded_rectangle(box, 12 * FINE, fill=color)

    # Clips: captions, video and sound. They run off the sides, where Play may cut.
    for left, right in ((-20, 150), (166, 372), (388, 560), (576, 846), (862, 1050)):
        bar(left, right, 306, 26, (255, 244, 230, 255))
    for left, right in ((-20, 268), (276, 640), (648, 1050)):
        bar(left, right, 342, 74, (23, 17, 14, 255))
    bar(-20, 1050, 426, 40, (74, 32, 14, 255))
    # Its waveform, the same at every run.
    for step in range(128):
        tall = 5 + (step * 37 % 23) * (1 + step % 5) / 5
        x = (4 + step * 8) * FINE
        draw.line([x, (446 - tall / 2) * FINE, x, (446 + tall / 2) * FINE], (255, 178, 102, 255), 3 * FINE)
    # The playhead.
    draw.line([512 * FINE, 292 * FINE, 512 * FINE, 480 * FINE], light, 4 * FINE)
    draw.ellipse([503 * FINE, 283 * FINE, 521 * FINE, 301 * FINE], fill=light)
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
