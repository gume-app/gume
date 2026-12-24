#!/usr/bin/env python3
"""Writes the licences of the Rust libraries inside libopencut.so, for the app's About screen.

    tools/rust-licences.py        # again whenever Cargo.lock changes

Needs cargo, with the libraries already fetched (any Android build does that).
"""
import os
import re
import subprocess
import tomllib
from pathlib import Path

ANDROID = Path(__file__).resolve().parent.parent
OUT = ANDROID / "app/src/main/assets/licenses/Rust-libraries.txt"
TARGETS = ("aarch64-linux-android", "x86_64-linux-android")
RULE = "\n\n" + "-" * 40 + "\n\n"


def texts(folder, licence):
    """The licence files of a library. Of a choice of licences, MIT's: the shortest one that names the authors."""
    files = sorted(file for file in folder.iterdir() if file.is_file() and re.match(r"(?i)(un)?licen[sc]e|copying|notice|copyright", file.name))
    mit = [file for file in files if re.search(r"(?i)mit", file.name)]
    if mit and "MIT" in licence and "AND" not in licence:
        files = mit + [file for file in files if re.match(r"(?i)notice|copyright", file.name)]
    # C and C++ sources that come along.
    files += [file for file in (folder / "whisper.cpp/LICENSE", folder / "third_party/fiat/LICENSE") if file.exists()]
    return [file.read_text(encoding="utf-8", errors="replace").strip() for file in files]


home = Path(os.environ.get("CARGO_HOME", Path.home() / ".cargo"))
used = {}
for target in TARGETS:
    tree = ["cargo", "tree", "--offline", "--locked", "-p", "opencut-android", "--target", target, "-e", "normal", "--prefix", "none", "--format", "{p}|{l}"]
    for line in subprocess.run(tree, cwd=ANDROID / "rust", check=True, stdout=subprocess.PIPE, text=True).stdout.splitlines():
        package, licence = line.removesuffix(" (*)").split("|")
        # With a path it is this repository's own.
        if "/" not in package:
            name, version = package.split()[:2]
            used[name, version.lstrip("v")] = licence
found = {}
missing = []
for (name, version), licence in used.items():
    folder = next(home.glob(f"registry/src/*/{name}-{version}"))
    own = texts(folder, licence)
    if not own:
        about = tomllib.loads((folder / "Cargo.toml").read_text(encoding="utf-8"))["package"]
        missing.append(f"{name} {version} ({licence}), {about.get('repository', 'no address')}, by {', '.join(about.get('authors', [])) or 'its contributors'}")
    for text in own:
        found.setdefault(text, []).append(name)
listed = [f"{name} {version}: {licence}" for (name, version), licence in used.items()] + ["The Rust standard library: MIT OR Apache-2.0"]

parts = ["The engine is built with these libraries:\n\n" + "\n".join(sorted(listed))]
if missing:
    parts.append("Published without a licence file, under the licence named here:\n\n" + "\n".join(sorted(missing)))
for text, names in sorted(found.items(), key=lambda each: sorted(each[1])):
    parts.append(", ".join(sorted(set(names))) + ":\n\n" + text)
OUT.write_text(RULE.join(parts) + "\n", encoding="utf-8")
print(f"{OUT.name}: {len(used)} libraries, {len(found)} texts, {OUT.stat().st_size // 1024} KB; without a file: {len(missing)}")
print("\n".join(missing))
