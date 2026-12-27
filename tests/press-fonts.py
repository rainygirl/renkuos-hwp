"""Compare PostScript names of aligned non-whitespace PDF characters.

A matching name need not imply a matching version or a pixel-identical glyph.
"""
import collections
import difflib
from pathlib import Path
import re
import sys

import pymupdf as pdf


def family(name):
    name = re.sub(r"^[A-Z]{6}\+", "", name)
    # Some Hancom PDF resources expose the Korean name as CP949 bytes.
    try:
        return name.encode("latin1").decode("cp949")
    except UnicodeError:
        return name


def letters(page):
    for block in page.get_text("rawdict", flags=0)["blocks"]:
        for line in block.get("lines", []):
            for span in line["spans"]:
                font = family(span["font"])
                for char in span["chars"]:
                    if char["c"].strip():
                        yield char["c"], font


def inspect(root):
    counts = collections.Counter()
    for export in sorted(root.glob("*.hwpx.render.pdf")):
        key = export.name.removesuffix(".hwpx.render.pdf")
        with pdf.open(root / (key + ".pdf")) as original, pdf.open(export) as result:
            if len(original) != len(result):
                raise ValueError(f"{key}: page count changed")
            for x, y in zip(original, result):
                left, right = list(letters(x)), list(letters(y))
                align = difflib.SequenceMatcher(
                    None, [c for c, _ in left], [c for c, _ in right], autojunk=False
                )
                for i, j, n in align.get_matching_blocks():
                    for k in range(n):
                        counts[left[i+k][1], right[j+k][1]] += 1
    if not counts:
        raise ValueError("No matched characters")
    print("reference_font", "rendered_font", "aligned_characters", sep="\t")
    for (a, b), n in counts.most_common():
        print(a, b, n, sep="\t")


if __name__ == "__main__":
    inspect(Path(sys.argv[1]))
