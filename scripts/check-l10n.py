#!/usr/bin/env python3
"""Fails when a key used in the Swift sources is missing from a language, or the languages differ."""
import re
import sys
from pathlib import Path

root = Path(__file__).resolve().parent.parent
used = set()
for swift in (root / "app/Sources/Tunnelbar").glob("*.swift"):
    used |= set(re.findall(r'\bL\("([A-Za-z0-9_.]+)"', swift.read_text()))

problems = []
tables = {}
for lproj in sorted((root / "app/Resources").glob("*.lproj")):
    text = (lproj / "Localizable.strings").read_text()
    tables[lproj.name] = set(re.findall(r'^"([A-Za-z0-9_.]+)"\s*=', text, re.M))
for name, keys in tables.items():
    for key in sorted(used - keys):
        problems.append(f"{name}: missing key {key}")
    for key in sorted(keys - used):
        problems.append(f"{name}: unused key {key}")
if problems:
    print("\n".join(problems))
    sys.exit(1)
print(f"l10n ok: {len(used)} keys, {len(tables)} languages")
