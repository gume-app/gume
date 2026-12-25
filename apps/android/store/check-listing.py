#!/usr/bin/env python3
"""Checks listing.md against Play's limits: title 30, short 80, full 4000 characters.
Also that the privacy policy names the app, as Google asks.

    store/check-listing.py                      # the name in gradle.properties
    store/check-listing.py --name "Outro Nome"
    store/check-listing.py --out <folder>       # also writes the texts, named, ready to paste
"""
import argparse
import html
import re
import sys
import unicodedata
from pathlib import Path

# No __pycache__ left in the repository.
sys.dont_write_bytecode = True
from art import app_name

LIMITS = {"title": 30, "short": 80, "full": 4000}
# What Google asks to leave out of titles and short descriptions, and other apps' names.
SELLING = r"\b(best|top|new|free|sale|discount|melhor|novo|nova|gr[aá]tis|gratuito|promo[cç][aã]o)\b|#1|!"
BRANDS = r"\b(capcut|inshot|kinemaster|canva|tiktok|instagram|reels|shorts|youtube|whatsapp|facebook|kdenlive|premiere|google|opencut)\b"

options = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
options.add_argument("--name")
options.add_argument("--out", type=Path)
chosen = options.parse_args()
name = chosen.name or app_name()
source = (Path(__file__).resolve().parent / "listing.md").read_text(encoding="utf-8")
texts = re.findall(r"<!-- (\S+) (title|short|full) -->\n```text\n(.*?)\n```", source, re.S)
languages = {language for language, _, _ in texts}
wrong = [f"{language}: a text is missing" for language in languages if sum(1 for l, _, _ in texts if l == language) != len(LIMITS)]
if not texts:
    wrong.append("no texts found")

for language, kind, template in texts:
    text = template.replace("{NAME}", name)
    size, limit = len(text), LIMITS[kind]
    print(f"{language} {kind}: {size} of {limit}")
    if size > limit:
        wrong.append(f"{language} {kind}: {size - limit} too many")
    # The app's own name may be any word.
    if found := re.search(BRANDS, template, re.I):
        wrong.append(f"{language} {kind}: names {found[0]}")
    if kind != "full" and (found := re.search(SELLING, template, re.I)):
        wrong.append(f"{language} {kind}: sells with {found[0]!r}")
    if any(unicodedata.category(letter) == "So" for letter in text):
        wrong.append(f"{language} {kind}: has a symbol or emoji")
    if chosen.out:
        folder = chosen.out / language
        folder.mkdir(parents=True, exist_ok=True)
        (folder / f"{kind}.txt").write_text(text + "\n", encoding="utf-8")

policy = (Path(__file__).resolve().parents[3] / "site/privacidade-android.html").read_text(encoding="utf-8")
for part in re.findall(r"<(title|h1)>(.*?)</", policy):
    if name not in html.unescape(part[1]):
        wrong.append(f"site/privacidade-android.html: its {part[0]} doesn't name {name}: {part[1]}")

raise SystemExit("\n".join(wrong) or None)
