"""Compare every recorded Windows picker slot, including blanks and duplicates."""
import argparse
import gzip
from pathlib import Path
import re
from check_areas import BASE, COUNTS


def expected(native):
    text = native.read_text(encoding='utf-8')
    for tab in range(1,4):
        part = text.split(f"primary[{tab}] = categories.size();",1)[1].split(f"limit[{tab}] =",1)[0]
        rows = re.findall(r'(?:Slots|Legacy)\((?:[23], )?"([^"]+)", 0x([0-9A-Fa-f]+), 0x([0-9A-Fa-f]+)\);',part)
        if len(rows) != COUNTS[tab]:
            raise ValueError(f"Missing native areas for tab {tab}")
        for index, (label, first, last) in enumerate(rows):
            codes = [n for n in range(int(first,16),int(last,16)+1)
                     if tab != 3 or 161 <= n % 256 <= 254]
            yield (tab,index), (label,codes)


def verify(path, native, progress=False):
    reference = dict(expected(native))
    cursors = {}
    complete = set()
    mismatch = []
    def records():
        for capture in path if isinstance(path,list) else [path]:
            with (gzip.open if capture.suffix=='.gz' else open)(capture,'rt',encoding='utf-8-sig') as src:
                yield from src
    for line in records():
        if not line.endswith('\n') and progress: break
        tag,tab,i,rest=line.rstrip('\r\n').split(' ',3)
        key=int(tab),int(i)
        name,values=reference[key]
        if tag=='AREA':
            count,title=rest.split(' ',1)
            if key in cursors or int(count)!=len(values) or title!=name:
                raise ValueError(f"Wrong or repeated area {key}: {title}")
            cursors[key]=0
        elif tag=='DATA':
            offset,block=rest.split(' ',1)
            pos=int(offset)
            if pos!=cursors[key] or key in complete:
                raise ValueError(f"Out-of-order data {key}: {pos}")
            for raw in block.split():
                actual=int(raw,16)
                if actual!=values[pos]:
                    mismatch.append((key,name,pos,values[pos],actual))
                pos+=1
            cursors[key]=pos
        elif tag=='WRAP':
            if key in complete or cursors[key]!=len(values) or int(rest,16)!=values[0]:
                raise ValueError(f"Bad end or wraparound {key}")
            complete.add(key)
        else:
            raise ValueError(f"Unknown record {tag}")
    for tab in range(1,4):
        n=sum(cursors.get(k,0) for k in reference if k[0]==tab)
        total=sum(len(v[1]) for k,v in reference.items() if k[0]==tab)
        print(f'Tab {tab}: {n}/{total}')
    print(f'{len(complete)}/{len(reference)} areas, {sum(cursors.values())} slots, {len(mismatch)} mismatches')
    if mismatch:
        raise ValueError(mismatch[:10])
    if not progress and len(complete)!=len(reference):
        raise ValueError('Incomplete capture')
    return len(complete)==len(reference)


if __name__=='__main__':
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('file',type=Path,nargs='*',default=[BASE/'areas2022/verified.gz'])
    parser.add_argument('--native',type=Path,default=BASE.parent/'native/Hanword2022Areas.inc')
    parser.add_argument('--progress',action='store_true')
    opts=parser.parse_args()
    verify(opts.file,opts.native,opts.progress)
