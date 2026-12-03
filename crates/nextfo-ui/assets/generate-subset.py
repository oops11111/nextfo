#!/usr/bin/env python3
"""Regenerate the embedded CJK subset font for nextfo-ui.

Reads every string in ``crates/nextfo-ui/src/copy.rs`` (the whole zh/en
copy table), adds the hardcoded marks the renderer draws
(``\u2460``--``\u2464``, ``\u2039``, ``\u26a0``, ``\u2022``, ``\u00b7``,
``\u2014``, ``\u2026``, the masked-link ``\u2022`` run) and printable
ASCII, then subsets face 2 (``Noto Sans CJK SC``, verified by name table,
never assumed from the face order) of the system Noto Sans CJK TTC.

Usage (from the repository root):

    python3 crates/nextfo-ui/assets/generate-subset.py

Requires fontTools (``pip install fonttools``). The script refuses to
write anything unless the TTC face name is exactly ``Noto Sans CJK SC``
and the subset cmap covers every requested character. The output is a
single TTF; glyphs outside the subset (file names, node names, other
user text) still render through the system-font fallback in the UI.

Source font: Noto Sans CJK, SIL Open Font License 1.1
(https://openfontlicense.org). See README.md in this directory.
"""

import pathlib
import re
import subprocess
import sys
import tempfile

ROOT = pathlib.Path(__file__).resolve().parents[3]
UI_SRC = ROOT / "crates" / "nextfo-ui" / "src"
ASSETS = ROOT / "crates" / "nextfo-ui" / "assets"
TTC = pathlib.Path("/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc")
FACE_NUMBER = 2
EXPECTED_FACE = "Noto Sans CJK SC"

# Hardcoded marks drawn by app.rs / model.rs outside the copy table.
EXTRA = "\u2460\u2461\u2462\u2463\u2464\u2039\u26a0\u2022\u00b7\u2014\u2026"


def copy_chars() -> set[str]:
    text = (UI_SRC / "copy.rs").read_text(encoding="utf-8")
    chars = set()
    for literal in re.findall(r'"([^"\\]*)"', text):
        chars.update(literal)
    chars.update(EXTRA)
    chars.update(chr(c) for c in range(0x20, 0x7F))
    return {c for c in chars if ord(c) >= 0x20}


def verify_face() -> None:
    from fontTools.ttLib import TTCollection

    faces = TTCollection(str(TTC)).fonts
    name = faces[FACE_NUMBER]["name"].getDebugName(1)
    if name != EXPECTED_FACE:
        raise SystemExit(
            f"face {FACE_NUMBER} is {name!r}, expected {EXPECTED_FACE!r}; refusing to subset"
        )


def main() -> None:
    chars = copy_chars()
    verify_face()
    with tempfile.TemporaryDirectory() as tmp:
        unicodes = pathlib.Path(tmp) / "unicodes.txt"
        unicodes.write_text(
            ",".join(f"U+{ord(c):04X}" for c in sorted(chars, key=ord)),
            encoding="utf-8",
        )
        out = pathlib.Path(tmp) / "subset.ttf"
        subprocess.run(
            [
                sys.executable,
                "-m",
                "fontTools.subset",
                str(TTC),
                f"--font-number={FACE_NUMBER}",
                f"--unicodes-file={unicodes}",
                f"--output-file={out}",
                "--no-hinting",
                "--desubroutinize",
                "--name-IDs=0,1,2,4,6",
                "--layout-features=kern",
            ],
            check=True,
        )
        from fontTools.ttLib import TTFont

        cmap = TTFont(str(out)).getBestCmap()
        missing = [c for c in chars if ord(c) not in cmap]
        if missing:
            raise SystemExit(f"subset is missing glyphs: {missing!r}")
        target = ASSETS / "noto-sans-cjk-sc-subset.ttf"
        target.write_bytes(out.read_bytes())
        codepoints = sorted(cmap)
        (ASSETS / "subset-unicodes.txt").write_text(
            "\n".join(f"U+{cp:04X}" for cp in codepoints) + "\n",
            encoding="utf-8",
        )
    print(f"wrote {target} ({target.stat().st_size} bytes, {len(chars)} chars)")


if __name__ == "__main__":
    main()
