"""Build a private RenkuHWP contour cache from Hanword 2022 Type 3 output."""
import argparse
from pathlib import Path
import re
import struct
import pymupdf

FACES = ('HGGGT', 'HGGMJ', 'HGJGT')
SYLLABLES = {ord(bytes((row, col)).decode('cp949'))
             for row in range(176, 201) for col in range(161, 255)}


def extract(pdf):
    paths = {}
    with pymupdf.open(pdf) as doc:
        for page in doc:
            fonts = {}
            for ref, _, kind, name, *_ in page.get_fonts():
                if kind != "Type3":
                    continue
                def obj(key):
                    return doc.xref_object(int(doc.xref_get_key(ref,key)[1].split()[0]))
                procs = dict(re.findall(r'/(HFT\d+) (\d+) 0 R',obj("CharProcs")))
                names = re.findall(r'/(HFT\d+)',obj("Encoding"))
                fonts[name] = [int(procs[n]) for n in names]
            for span in page.get_texttrace():
                if span["font"] not in fonts:
                    continue
                for code, glyph, *_ in span["chars"]:
                    if code not in SYLLABLES:
                        continue
                    stream = doc.xref_stream(fonts[span["font"]][glyph])
                    data = bytearray()
                    for line in stream.split(b'd1',1)[1].splitlines():
                        parts = line.split()
                        if not parts or parts == [b'f']:
                            continue
                        op = parts.pop().decode()
                        if len(parts) != {'m':2,'l':2,'c':6,'h':0}[op]:
                            raise ValueError('Invalid contour')
                        data.extend(op.encode())
                        data.extend(struct.pack('<'+'h'*len(parts),*map(int,parts)))
                    if not data.startswith(b'm') or paths.setdefault(code,data)!=data:
                        raise ValueError('Ambiguous glyph')
    if paths.keys()!=SYLLABLES:
        raise ValueError(f'Expected 2350 HFT syllables, found {len(paths)} in {pdf}')
    return paths


def build(folder):
    for i, name in enumerate(FACES):
        raw = (folder/(name+'.HFT')).read_bytes()
        if not raw.startswith(b'Han Unified Font File 1.0'):
            raise ValueError(name)
        paths = extract(folder/f'out{i}.PDF')
        result = bytearray(b'RHF1'+struct.pack('<I',len(raw))+raw)
        for ch, data in sorted(paths.items()):
            result.extend(struct.pack('<HH',ch,len(data)))
            result.extend(data)
        with (folder/(name+'.rhf')).open('xb') as dst:
            dst.write(result)
        print(name,len(paths))


if __name__=='__main__':
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('folder',type=Path)
    build(parser.parse_args().folder)
