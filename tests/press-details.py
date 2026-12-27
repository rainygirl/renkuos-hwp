"""Report actual pixel differences and per-font position errors for paired PDFs."""
from collections import Counter
from pathlib import Path
import argparse
import csv
import sys

import pymupdf as pdf


def letters(page):
    for block in page.get_text("rawdict", flags=0)["blocks"]:
        for line in block.get("lines", []):
            for span in line["spans"]:
                for char in span["chars"]:
                    if char["c"].strip():
                        yield char["c"], char["origin"], span["font"]


def report(root, dpi):
    out = csv.writer(sys.stdout, delimiter="\t", lineterminator="\n")
    out.writerow(["document", "page", "dpi", "pixels", "different_pixels",
                  "different_percent", "chars", "x_errors", "y_errors",
                  "max_abs_x_pt", "reference_fonts_with_x_errors"])
    pages = 0
    for original in sorted(root.glob("*.pdf")):
        rendered = original.with_suffix(".render.pdf")
        if not rendered.is_file():
            continue
        with pdf.open(original) as ref, pdf.open(rendered) as new:
            if len(ref) != len(new):
                raise ValueError(f"{original}: page count differs")
            for number, (a, b) in enumerate(zip(ref, new), 1):
                if a.rect != b.rect:
                    raise ValueError(f"{original} p.{number}: page size differs")
                old, current = list(letters(a)), list(letters(b))
                if [t[0] for t in old] != [t[0] for t in current]:
                    raise ValueError(f"{original} p.{number}: text differs")
                fonts = Counter()
                y_errors = 0
                maximum = 0
                for (_, (x, y), face), (_, (u, v), _) in zip(old, current):
                    maximum = max(maximum, abs(x-u))
                    if abs(x-u) >= 0.01:
                        fonts[face] += 1
                    y_errors += abs(y-v) >= 0.01
                left, right = [p.get_pixmap(dpi=dpi, colorspace=pdf.csRGB,
                                            alpha=False).samples for p in (a, b)]
                total = len(left) // 3
                changed = sum(i != j for i, j in zip(zip(*[iter(left)]*3),
                                                      zip(*[iter(right)]*3)))
                out.writerow([original.stem, number, dpi, total, changed,
                              round(100*changed/total, 4), len(old),
                              sum(fonts.values()), y_errors, round(maximum, 5),
                              ", ".join(f"{k}={v}" for k,v in fonts.most_common())])
                pages += 1
    if not pages:
        raise ValueError("no paired PDFs")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path)
    parser.add_argument("--dpi", type=int, default=72)
    args = parser.parse_args()
    report(args.directory, args.dpi)
