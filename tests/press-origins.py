"""Compare positions in PDF points for matched non-whitespace characters."""
import difflib
from pathlib import Path
from statistics import median
import sys

import pymupdf as pdf


def origins(page):
    return [
        (char["c"], char["origin"])
        for block in page.get_text("rawdict", flags=0)["blocks"]
        for line in block.get("lines", [])
        for span in line["spans"]
        for char in span["chars"]
        if char["c"].strip()
    ]


def measure(ref, exported):
    count = 0
    dx, dy = [], []
    with pdf.open(ref) as expected, pdf.open(exported) as actual:
        if len(expected) != len(actual):
            raise ValueError(f"{ref}: page count changed")
        for page, other in zip(expected, actual):
            left, right = origins(page), origins(other)
            count += len(left)
            matcher = difflib.SequenceMatcher(
                None, [x[0] for x in left], [x[0] for x in right], autojunk=False
            )
            for i, j, n in matcher.get_matching_blocks():
                for k in range(n):
                    x, y = left[i+k][1]
                    u, v = right[j+k][1]
                    dx.append(abs(x-u))
                    dy.append(abs(y-v))
    return count, dx, dy


def row(label, count, dx, dy):
    errors = [round(median(a), 4) if a else "-" for a in (dx, dy)]
    near = sum(max(x, y) < 0.01 for x, y in zip(dx, dy))
    print(label, count, len(dx), *errors, near, sum(y >= 0.01 for y in dy),
          sum(x >= 0.01 for x in dx), round(max(dx,default=0),4),
          round(max(dy,default=0),4), round(sum(dx)/len(dx),5) if dx else "-", sep="\t")


if __name__ == "__main__":
    root = Path(sys.argv[1])
    total, xs, ys = 0, [], []
    print("id", "reference_chars", "matched_chars", "median_abs_x_pt",
          "median_abs_y_pt", "both_under_0.01pt", "y_off_by_at_least_0.01pt",
          "x_off_by_at_least_0.01pt", "max_x_pt","max_y_pt","mean_abs_x_pt", sep="\t")
    exports = Path(sys.argv[2]) if len(sys.argv)>2 else root
    for original in sorted(root.glob("*.pdf")):
        key = original.stem
        if key.endswith(".render"):
            continue
        candidates = [exports / (key + ext) for ext in (".render.pdf",".hwpx.render.pdf",".hwp.render.pdf")]
        paths = [p for p in candidates if p.exists()]
        if not paths:
            continue
        path = max(paths, key=lambda p:p.stat().st_mtime_ns)
        size, dx, dy = measure(root / (key + ".pdf"), path)
        row(key, size, dx, dy)
        total += size
        xs.extend(dx)
        ys.extend(dy)
    row("total", total, xs, ys)
    sys.exit(0 if xs else 1)
