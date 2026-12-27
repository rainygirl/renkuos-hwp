"""Compare old and new character placement against the same Windows print run."""
import argparse
import csv
from importlib import import_module
from pathlib import Path
import sys

import pymupdf as pdf

letters = import_module("press-details").letters


def compare(previous, current):
    writer = csv.writer(sys.stdout, delimiter="\t", lineterminator="\n")
    writer.writerow(["document", "page", "chars", "x_fixed", "x_regressed", "x_still_off"])
    for path in sorted(current.glob("?????.pdf")):
        name = path.with_suffix(".render.pdf").name
        with pdf.open(path) as ref, pdf.open(previous / name) as old, pdf.open(current / name) as new:
            for page, (r, a, b) in enumerate(zip(ref, old, new, strict=True), 1):
                counts = [0] * 4
                for source, before, after in zip(letters(r), letters(a), letters(b), strict=True):
                    if source[0] != before[0] or source[0] != after[0]:
                        raise ValueError(f"{path.name} page {page} text differs")
                    x = source[1][0]
                    was = abs(x - before[1][0]) >= .01
                    now = abs(x - after[1][0]) >= .01
                    counts[was + 2 * now] += 1
                writer.writerow([path.stem, page, sum(counts), *counts[1:]])


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("previous", type=Path)
    parser.add_argument("current", type=Path)
    args = parser.parse_args()
    compare(args.previous, args.current)
