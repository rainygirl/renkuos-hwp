"""Compare the ordered Hanword 2022 UI captures with the native character picker."""
import argparse
from pathlib import Path
import re

BASE = Path(__file__).resolve().parent
COUNTS = (30, 151, 29, 13)


def capture(filename, tab):
    rows = []
    for line in filename.read_text(encoding="utf-8-sig").splitlines():
        kind, i, name, first, last, size, codes = line.split("\t")
        if kind != f"TAB{tab}" or int(i) != len(rows):
            raise ValueError(f"{filename}: unexpected row {i}")
        numbers = [int(v, 16) for v in codes.split()]
        lo, hi = int(first, 16), int(last, 16)
        if not 0 <= lo <= hi <= 0x10ffff and tab != 0:
            raise ValueError(f"{name}: reversed interval")
        if tab == 0:
            if len(numbers) != int(size) or numbers[0] != lo or numbers[-1] != hi:
                raise ValueError(f"{name}: incomplete capture")
            rows.append((name, numbers))
        else:
            ordered = range(lo, hi+1)
            if tab == 3:
                ordered = [n for n in ordered if 0xa1 <= (n & 255) <= 0xfe]
            if numbers != [ordered[1], ordered[min(len(ordered)-1, 17)]]:
                raise ValueError(f"{name}: unexpected horizontal or vertical step")
            lines = max(11, (len(ordered)+15)//16)
            if int(size) != 60*lines+8:
                raise ValueError(f"{name}: unexpected height")
            rows.append((name, [lo, hi]))
    if len(rows) != COUNTS[tab]:
        raise ValueError(f"{filename}: expected {COUNTS[tab]} areas")
    return rows


def verify(folder, native):
    src = native.read_text(encoding="utf-8")
    users = re.findall(r'User\("([^"]+)", \{([^}]+)\}\);', src)
    actual = [[(name, [int(x, 16) for x in re.findall(r"0x([a-fA-F0-9]+)", data)])
               for name, data in users]]
    for t in range(1, 4):
        section = src.split(f"primary[{t}] = categories.size();", 1)[1].split(f"limit[{t}] =", 1)[0]
        spans = re.findall(r'\("([^"]+)", 0x([0-9A-Fa-f]+), 0x([0-9A-Fa-f]+)\);', section.replace(f'({t}, "', '("'))
        actual.append([(name, [int(a, 16), int(b, 16)]) for name, a, b in spans])
    for tab, got in enumerate(actual):
        want = capture(folder/f"tab-{tab}.tsv", tab)
        if len(want) != len(got):
            raise ValueError(f"Tab {tab}: {len(got)} instead of {len(want)}")
        for i, (x, y) in enumerate(zip(want, got)):
            if x != y:
                raise ValueError(f"Tab {tab}, row {i}: {x[0]} does not match")
        print(f"Tab {tab}: {len(got)} areas OK")
    wrap = folder/"wrap.txt"
    if wrap.exists():
        measured = wrap.read_text(encoding="utf-8").splitlines()
        if len(measured) != COUNTS[0]:
            raise ValueError("Expected 30 wraparound checks")
        for j, row in enumerate(measured):
            kind, i, h, start, end, right = row.split()
            label, cells = actual[0][j]
            if (kind != "SIZE" or int(i) != j or int(start,16) != cells[0]
                    or int(end,16) != cells[-1] or start != right
                    or int(h) != max(11, (len(cells)+15)//16)*60 + 8):
                raise ValueError(f"{label}: wraparound or height does not match")
    print(sum(len(data) for _, data in actual[0]), "user slots OK")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("folder", type=Path, nargs="?", default=BASE/"areas2022")
    parser.add_argument("--native", type=Path, default=BASE.parent/"native/Hanword2022Areas.inc")
    opts = parser.parse_args()
    verify(opts.folder, opts.native)
