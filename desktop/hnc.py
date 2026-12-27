"""Produce uncompressed Hangul 97 test documents and read a desktop HWPX save."""
import argparse
from pathlib import Path
import re
from struct import pack, pack_into
import xml.etree.ElementTree as ET
from zipfile import ZipFile

ROOT = Path(__file__).resolve().parent
# Every file has the same independent controls and uniquely numbered cells.
CONTROLS = {0x343A: "★", 0x4000: "伽", 0x8861: "가"}
RANGES = {"letters": (0x80, 0x2000), "basic": (0x4000, 0x5318),
          "symbols": (0x2000, 0x4000), "hanja": (0x5318, 0x8000),
          "syllables": (0x8000, 0x10000)}


def document(codes):
    header = bytearray(1166)
    header[:30] = b"HWP Document File V3.00 \x1a\x01\x02\x03\x04\x05"
    pack_into("<BB8H", header, 34, 3, 0, 16838, 11906, 900, 900, 1000, 1000, 400, 400)
    pack_into("<HH", header, 128, 1, 1)
    header[155] = 1
    font = pack("<H40s", 1, b"Batang")
    char_shape = pack("<H7x7B15x", 180, *([100]*7))
    paragraph = bytearray(187)
    pack_into("<H", paragraph, 6, 160)
    paragraph[10] = 100
    paragraph[172] = 1
    out = header + font*7 + pack("<H20s", 1, b"Normal") + char_shape + paragraph
    for i in range(0, len(codes), 4):
        line = bytearray()
        for code in codes[i:i+4]:
            line += f"#{code:04X}[".encode("utf-16le") + pack("<H", code) + "] ".encode("utf-16le")
        line += pack("<H", 13)
        out += pack("<BHH7x", 0, len(line)//2, 1) + char_shape + paragraph
        out += pack("<7H", 0, 0, 288, (i//4%50)*288, 0, 0, 0) + line
    return out + bytes(43+8)


def bases(start, stop):
    yield start
    yield from range(4096 if start == 128 else start+4096, stop, 4096)


def generate():
    path = ROOT/"probes"
    path.mkdir(exist_ok=True)
    for kind, (start, stop) in RANGES.items():
        for base in bases(start, stop):
            codes = [c for c in range(base, min(stop, 4096 if base == 128 else base+4096)) if c not in CONTROLS]
            (path/f"{kind}-{base:04X}.hwp").write_bytes(document([*CONTROLS]+codes))


def extract(file):
    kind, start = file.stem.split("-")
    low, high = RANGES[kind]
    base = int(start, 16)
    if base not in bases(low, high):
        raise ValueError(file)
    result = {}
    with ZipFile(file) as z:
        for part in z.infolist():
            if not re.fullmatch("Contents/section[0-9]+[.]xml", part.filename):
                continue
            if part.file_size > 16*1024*1024:
                raise ValueError("Oversized test document")
            root = ET.fromstring(z.read(part))
            for p in root.iter():
                if p.tag.rsplit("}", 1)[-1] != "p":
                    continue
                text = "".join(t.text or "" for t in p.iter() if t.tag.rsplit("}",1)[-1]=="t")
                for code, value in re.findall(r"#([0-9A-F]{4})\[(.*?)\](?=\s*#|\s*$)", text):
                    n = int(code, 16)
                    if n in result or (n not in CONTROLS and not base <= n < min(4096 if base == 128 else base+4096, high)):
                        raise ValueError(f"Unexpected key {code}")
                    result[n] = value
    if any(result.get(n) != value for n, value in CONTROLS.items()):
        raise ValueError(f"{file}: failed conversion controls")
    for n in CONTROLS:
        del result[n]
    for n, value in result.items():
        # Never turn a converter replacement marker into a positive mapping.
        if not value or value in ("?", "�", "\u3000", "\u2028", "\u2029") or len(value)>8:
            continue
        if (value == "〓" and n not in (0x1fd1, 0x344b)) or kind != "symbols" and (not value.strip() or value in ("□", "■")):
            continue
        if any(ord(c)<32 or 127<=ord(c)<160 or c=="�" for c in value):
            continue
        if kind=="hanja" and not (len(value)==1 and
                (0x2e80<=ord(value)<=0x2eff or 0x3400<=ord(value)<=0x9fff or 0xe000<=ord(value)<=0xfaff or
                 0x20000<=ord(value)<=0x323af or 0xf0000<=ord(value)<=0xffffd)):
            continue
        yield n, value


def profile(folder, dest):
    version=folder/"version.txt"
    if version.exists() and not re.match(r"^13[.,]", version.read_text(encoding="utf-8-sig").strip()):
        raise ValueError("Expected Hanword 2024 (13.x)")
    found={}
    for file in sorted(folder.glob("*.hwpx")):
        if file.stem.split("-")[0] not in RANGES:
            continue
        for code, value in extract(file):
            if found.setdefault(code,value)!=value:
                raise ValueError(f"Conflicting HNC {code:04X}")
    if not found:
        raise ValueError("No HNC conversions")
    lines=["Hanword2024/1"]+[f"{c:04X}\t{v}" for c,v in sorted(found.items())]
    order=folder/"areas.tsv"
    if order.exists():
        lines+=order.read_text(encoding="utf-8-sig").splitlines()
    with dest.open("x", encoding="utf-8",newline="\n") as out:
        out.write("\n".join(lines)+"\n")
    for kind,(a,b) in RANGES.items():
        print(kind, sum(a<=n<b for n in found), "/", b-a-sum(a<=n<b for n in CONTROLS))
    print(len(found), dest)


if __name__=="__main__":
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--generate",action="store_true")
    parser.add_argument("folder",nargs="?",type=Path)
    parser.add_argument("output",nargs="?",type=Path)
    args=parser.parse_args()
    if args.generate:
        generate()
    elif args.folder and args.output:
        profile(args.folder,args.output)
    else:
        parser.error("use --generate or provide folder and output file")
