#!/usr/bin/env python3
"""Checks the store texts against Apple's limits: apps/ios/tools/check-listing.py"""
import re
import sys
from pathlib import Path

LIMITS = {"name": 30, "subtitle": 30, "keywords": 100, "promo": 170, "description": 4000}
text = (Path(__file__).resolve().parent.parent / "store/listing.md").read_text(encoding="utf-8")
found = re.findall(r"<!-- (\w+) (\w+) -->\n```text\n(.*?)\n```", text, re.S)
wrong = [] if len(found) == 2 * len(LIMITS) else ["a text is missing"]
for language, kind, words in found:
    # Apple counts keywords in bytes, the others in characters.
    size = len(words.encode() if kind == "keywords" else words)
    print(f"{language} {kind}: {size} of {LIMITS[kind]}")
    if size > LIMITS[kind]:
        wrong.append(f"{language} {kind} is too long")
    # Other apps' names, and this one's old name.
    wrong += [f"{language} {kind} names {name}" for name in ("OpenCut", "CapCut", "Android") if name.lower() in words.lower()]
sys.exit("\n".join(wrong) or 0)
