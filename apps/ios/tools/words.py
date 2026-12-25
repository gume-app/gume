#!/usr/bin/env python3
"""Writes Gume/Resources/engine-words.json: what the engine says and its
choices, in Portuguese and English, taken from the Android app's strings so
both say the same. Run it again when those change:  apps/ios/tools/words.py"""
import json
import re
import xml.etree.ElementTree as xml
from pathlib import Path

apps = Path(__file__).resolve().parents[2]


def plain(text):
    text = re.sub(r"\\(.)", r"\1", text or "").strip('"')
    # It may be an iPad.
    return re.sub(r"\bphone\b", "device", text.replace("celular", "aparelho"))


def read(folder):
    tree = xml.parse(apps / f"android/app/src/main/res/{folder}/strings_engine.xml").getroot()
    words = {}
    for item in tree.find("string-array[@name='engine_labels']"):
        name, label = plain(item.text).split("=", 1)
        words[name] = label
    for text in tree.findall("string"):
        if text.get("name").startswith("engine_error_"):
            words["error." + text.get("name")[len("engine_error_"):]] = plain(text.text)
    return words


words = {"en": read("values"), "pt": read("values-pt")}
target = apps / "ios/Gume/Resources/engine-words.json"
target.write_text(json.dumps(words, ensure_ascii=False, indent=1, sort_keys=True) + "\n", encoding="utf-8")
print({language: len(found) for language, found in words.items()})
