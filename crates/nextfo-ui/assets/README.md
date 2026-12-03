# Embedded CJK font

`noto-sans-cjk-sc-subset.ttf` (about 71 KB) is a subset of Noto Sans
CJK SC Regular, embedded in the UI binary (`fonts::embedded_cjk`) and
loaded first. It covers every character in the zh/en copy table
(`crates/nextfo-ui/src/copy.rs`), the hardcoded marks the renderer
draws, and printable ASCII — 434 code points, listed in
`subset-unicodes.txt` (taken from the subset's own cmap). Glyphs
outside the subset (file names, node names, other user-supplied text)
render through the system-font fallback (`fonts::load_first`), so a
machine without a CJK system font still shows all fixed UI text, and a
machine with one still shows arbitrary names.

Source: Noto Sans CJK Regular TTC, face 2, name-table verified as
"Noto Sans CJK SC". Noto Sans CJK is released under the SIL Open Font
License, Version 1.1 (https://openfontlicense.org); the subset keeps
the OFL copyright notice in its name table (name ID 0). The complete
upstream license is included in `OFL-1.1-Noto-Sans-CJK.txt`.

Regenerate with:

    python3 crates/nextfo-ui/assets/generate-subset.py

The script refuses to run unless the TTC face name matches, and
refuses to write unless the subset cmap covers every requested
character. Do not commit a full TTC: the subset must stay small
(target at most 1 MB).
