"""Keep only measured, matching 256-cell blocks and independently checked wraps."""
import argparse
import gzip
from pathlib import Path
from verify_cells import BASE, expected, verify


def build(files, directory, native):
    reference = dict(expected(native))
    data, headers, wraps = {}, {}, {}
    rejected = []
    for capture in files:
        active = None
        with (gzip.open if capture.suffix == '.gz' else open)(capture, 'rt', encoding='utf-8-sig') as src:
            for line in src:
                if not line.endswith('\n') or not line.startswith(('AREA ', 'DATA ', 'WRAP ')):
                    continue
                tag, tab, index, body = line.rstrip('\r\n').split(' ', 3)
                k = int(tab), int(index)
                label, codes = reference[k]
                if tag == 'AREA':
                    count, name = body.split(' ', 1)
                    if int(count) != len(codes) or name != label:
                        raise ValueError(f'Unexpected region {k}: {body}')
                    headers[k] = line
                    active = k
                    end = None
                    continue
                if k != active:
                    raise ValueError(f'Missing area header at {line[:40]}')
                if tag == 'DATA':
                    start, block = body.split(' ', 1)
                    start = int(start)
                    values = [int(v, 16) for v in block.split()]
                    end = start + len(values)
                    if (start < 0 or start % 256 or not values or end != min(len(codes), start+256)
                            or codes[start:end] != values):
                        end = None
                        rejected.append(line)
                    else:
                        data[k, start] = line
                elif end == len(codes) and int(body, 16) == codes[0]:
                    wraps[k] = line
                else:
                    rejected.append(line)
    passed, partial, remaining = [], [], []
    for k, (label, codes) in reference.items():
        records = []
        offset = 0
        while (k, offset) in data:
            records.append(data[k, offset])
            offset = min(len(codes), offset+256)
        if offset == len(codes) and k in wraps:
            passed.extend([headers[k], *records, wraps[k]])
        else:
            if offset == len(codes):
                records.pop()
                offset = len(records)*256
            if records:
                partial.extend([headers[k], *records])
            remaining.append(f'{k[0]}\t{k[1]}\t{offset}\n')
    directory.mkdir(exist_ok=True, parents=True)
    for name, lines in [('verified', passed), ('partial', partial), ('rejected', rejected)]:
        temp = directory / (name+'.tmp')
        temp.write_bytes(gzip.compress(''.join(lines).encode(), mtime=0))
        temp.replace(directory / (name+'.gz'))
    (directory/'pending.tsv').write_text(''.join(remaining),encoding='utf8')
    verify(directory/'verified.gz', native, progress=bool(remaining))
    print(f'{len(remaining)} areas pending, {len(rejected)} rejected records')
    return remaining


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('captures', type=Path, nargs='+')
    parser.add_argument('--out', type=Path, required=True)
    args = parser.parse_args()
    build(args.captures, args.out, BASE.parent/'native/Hanword2022Areas.inc')
