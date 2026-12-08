"""Makes the overlay's Inter fonts (crates/larp-gpu/assets/fonts/).

Input: the static TTFs of the official Inter release (https://github.com/rsms/inter,
release 4.1, `extras/ttf/Inter-{Regular,Medium,SemiBold}.ttf`). Output: the same three
weights cut down to the characters the menu's languages use (Latin, Latin-1, Latin
Extended-A, Cyrillic, punctuation, arrows; Chinese falls back to Windows' own fonts),
without hinting or layout tables, with the release's pair kerning flattened into a
`kern` table (the overlay's rasteriser reads `kern`, not GPOS).

Usage (fontTools 4.x):
    python tools/inter-subset/subset.py <folder with the three TTFs>
"""

import json
import pathlib
import sys

from fontTools import subset
from fontTools.ttLib import TTFont, newTable
from fontTools.ttLib.tables._k_e_r_n import KernTable_format_0

ROOT = pathlib.Path(__file__).resolve().parents[2]
OUT = ROOT / "crates" / "larp-gpu" / "assets" / "fonts"
WEIGHTS = ["Regular", "Medium", "SemiBold"]
# Pairs whose adjustment is smaller than this (font units, 2048 a em) are left out:
# under a tenth of a pixel at the menu's sizes.
LEAST = 12
PAIRS_PER_TABLE = 10000


def wanted_chars():
    chars = set(range(0x20, 0x7F)) | set(range(0xA0, 0x180)) | set(range(0x400, 0x460))
    chars |= set(range(0x2010, 0x2028)) | set(range(0x2030, 0x203B))
    chars |= {0x2190, 0x2191, 0x2192, 0x2193, 0x2212, 0x2248, 0x2260, 0x2264, 0x2265, 0x20AC, 0x2116, 0x2122}
    for path in sorted((ROOT / "locales").glob("*.json")):
        if path.stem.startswith("zh"):
            continue
        data = json.loads(path.read_text(encoding="utf-8"))
        for text in data["messages"].values():
            chars |= {ord(c) for c in text}
        chars |= {ord(c) for c in data.get("name", "")}
    return chars


def pair_values(font):
    """The GPOS `kern` feature's horizontal pair adjustments, by glyph name."""
    gpos = font["GPOS"].table
    order = font.getGlyphOrder()
    lookups = set()
    for record in gpos.FeatureList.FeatureRecord:
        if record.FeatureTag == "kern":
            lookups.update(record.Feature.LookupListIndex)
    total = {}
    for index in sorted(lookups):
        lookup = gpos.LookupList.Lookup[index]
        found = {}
        for sub in lookup.SubTable:
            if lookup.LookupType == 9:
                sub = sub.ExtSubTable
            if sub.LookupType != 2:
                continue
            firsts = sub.Coverage.glyphs
            if sub.Format == 1:
                for first, pairs in zip(firsts, sub.PairSet):
                    for rec in pairs.PairValueRecord:
                        v = getattr(rec.Value1, "XAdvance", 0) if rec.Value1 else 0
                        found.setdefault((first, rec.SecondGlyph), v)
            elif sub.Format == 2:
                c1 = sub.ClassDef1.classDefs
                c2 = sub.ClassDef2.classDefs
                seconds = {}
                for g in order:
                    seconds.setdefault(c2.get(g, 0), []).append(g)
                for first in firsts:
                    row = sub.Class1Record[c1.get(first, 0)]
                    for k, rec in enumerate(row.Class2Record):
                        v = getattr(rec.Value1, "XAdvance", 0) if rec.Value1 else 0
                        if v == 0:
                            continue
                        for second in seconds.get(k, []):
                            found.setdefault((first, second), v)
        for pair, v in found.items():
            total[pair] = total.get(pair, 0) + v
    return {p: v for p, v in total.items() if abs(v) >= LEAST}


def make(source, weight, chars):
    options = subset.Options()
    options.layout_features = ["kern"]
    options.hinting = False
    options.desubroutinize = True
    options.name_IDs = ["*"]
    options.notdef_outline = True
    options.glyph_names = False
    font = TTFont(source)
    sub = subset.Subsetter(options)
    sub.populate(unicodes=chars)
    sub.subset(font)
    pairs = pair_values(font)
    kern = newTable("kern")
    kern.version = 0
    kern.kernTables = []
    items = sorted(pairs.items(), key=lambda kv: (font.getGlyphID(kv[0][0]), font.getGlyphID(kv[0][1])))
    for start in range(0, len(items), PAIRS_PER_TABLE):
        table = KernTable_format_0()
        table.version = 0
        table.coverage = 1
        table.format = 0
        table.tupleIndex = None
        table.apple = False
        table.kernTable = dict(items[start:start + PAIRS_PER_TABLE])
        kern.kernTables.append(table)
    font["kern"] = kern
    for tag in ["GPOS", "GSUB", "GDEF", "STAT", "DSIG"]:
        if tag in font:
            del font[tag]
    OUT.mkdir(parents=True, exist_ok=True)
    out = OUT / f"Inter-{weight}.ttf"
    font.save(out)
    print(f"{out.name}: {len(font.getGlyphOrder())} glyphs, {len(pairs)} kerning pairs, {out.stat().st_size} bytes")


def main():
    folder = pathlib.Path(sys.argv[1])
    chars = wanted_chars()
    for weight in WEIGHTS:
        make(folder / f"Inter-{weight}.ttf", weight, chars)


if __name__ == "__main__":
    main()
