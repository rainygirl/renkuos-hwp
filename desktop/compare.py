"""Compare all 17 Hanword exports against the shipped HNC mappings."""
import argparse
from pathlib import Path
import re
from hnc import CONTROLS, RANGES, bases, extract


def compare(folder, table):
    version = (folder/"version.txt").read_text(encoding="utf-8-sig").strip()
    if not re.fullmatch(r"(12|13)([.,] *[0-9]+){1,3}", version):
        raise ValueError("Expected a Windows Hanword 12.x or 13.x capture")
    lines = table.read_text(encoding="utf-8").split("\n")
    if lines[0] != "Hanword2022/1":
        raise ValueError("Expected the built-in Hanword2022.tsv")
    reference = {int(row[:4], 16): row[5:] for row in lines[1:] if row}
    actual = dict(CONTROLS)
    for name, (low, high) in RANGES.items():
        for start in bases(low, high):
            actual.update(extract(folder/f"{name}-{start:04X}.hwpx"))
    mismatch = [n for n in sorted(reference.keys() | actual.keys())
                if reference.get(n) != actual.get(n)]
    print(f"Hanword {version}: {len(actual)} mappings, {len(mismatch)} differences")
    for n in mismatch:
        print(f"{n:04X}\t{reference.get(n)!r}\t{actual.get(n)!r}")
    return bool(mismatch)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("folder", type=Path)
    parser.add_argument("--table", type=Path,
                        default=Path(__file__).resolve().parents[1]/"native/Hanword2022.tsv")
    args = parser.parse_args()
    raise SystemExit(compare(args.folder, args.table))
