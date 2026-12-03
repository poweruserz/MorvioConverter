"""Converts the C# app's .resx translations to the JSON files the Morvio app reads.

Usage: python tools/resx_to_json.py
Writes app/ui/i18n/<culture>.json and app/ui/i18n/languages.json. As .NET does, a culture
falls back to its neutral culture (ru-RU to ru) and then to English, so each file holds
its neutral culture's strings under its own; a missing key falls back to English in the app.
"""

import json
import re
import xml.etree.ElementTree as ET
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SOURCE = ROOT / "Application/MorvioConverter/Properties"
TARGET = ROOT / "app/ui/i18n"


def strings(path: Path) -> dict[str, str]:
    """The text entries of a .resx file; images and other typed entries are left out."""
    entries = {}
    for data in ET.parse(path).getroot().iter("data"):
        value = data.find("value")
        if data.get("type") is None and data.get("mimetype") is None and value is not None:
            entries[data.get("name")] = value.text or ""
    return entries


def culture(path: Path) -> str:
    # Resources.fr-FR.resx -> fr-FR; the Urdu file is named MorvioConverter.ur.resx.
    match = re.fullmatch(r"\w+\.([A-Za-z-]+)\.resx", path.name)
    code = match.group(1) if match else "en"
    language, _, region = code.partition("-")
    return f"{language}-{region.upper()}" if region and len(region) == 2 else code


def main() -> None:
    base = strings(SOURCE / "Resources.resx")
    # The template entries Visual Studio adds to a new .resx file.
    for junk in ("Name1",):
        base.pop(junk, None)
    files = {culture(p): strings(p) for p in SOURCE.glob("*.resx") if p.name != "Resources.resx"}
    files["en"] = {**base, **files.get("en", {})}

    neutral = {code for code in files if "-" not in code}
    merged = {}
    for code, entries in files.items():
        language = code.split("-")[0]
        if code in neutral and any(c.startswith(code + "-") for c in files):
            continue  # folded into its specific cultures below
        parent = files.get(language, {}) if code != language and language != "en" else {}
        merged[code] = {k: v for k, v in {**parent, **entries}.items() if k in base}

    assert set(merged["en"]) == set(base), "English must have every key"
    TARGET.mkdir(parents=True, exist_ok=True)
    for old in TARGET.glob("*.json"):
        old.unlink()
    for code, entries in merged.items():
        text = json.dumps(dict(sorted(entries.items())), ensure_ascii=False, indent=1)
        (TARGET / f"{code}.json").write_text(text + "\n", "utf-8")
    (TARGET / "languages.json").write_text(json.dumps(sorted(merged)) + "\n", "utf-8")
    print(f"{len(merged)} languages, {len(base)} keys -> {TARGET.relative_to(ROOT)}")


if __name__ == "__main__":
    main()
