"""Compare local RHF records with Hanword 2022 Type 3 samples. No font export."""
from pathlib import Path
import re
import struct
import sys
import pymupdf

def records(path):
    data = path.read_bytes()
    assert data[:4] == b'RHF1'
    pos = 8 + struct.unpack_from('<I',data,4)[0]
    result = {}
    while pos < len(data):
        code, size = struct.unpack_from('<HH',data,pos)
        pos += 4
        end = pos + size
        commands = []
        while pos < end:
            op = chr(data[pos])
            pos += 1
            n = {'m':2,'l':2,'c':6,'h':0}[op]
            commands.extend(map(str,struct.unpack_from('<'+'h'*n,data,pos)))
            commands.append(op)
            pos += 2*n
        assert pos == end and code not in result
        result[code] = commands
    return result

def reference(path):
    result = {}
    with pymupdf.open(path) as doc:
        fonts = {r[0] for page in doc for r in page.get_fonts() if r[2]=='Type3'}
        for font in fonts:
            def ref(key):
                return int(doc.xref_get_key(font,key)[1].split()[0])
            mapping = {}
            for line in doc.xref_stream(ref('ToUnicode')).decode().splitlines():
                if not re.match(r'^<[0-9a-fA-F]{2}>',line):
                    continue
                seq = [int(h,16) for h in re.findall('<([0-9a-fA-F]+)>',line)]
                for i in range(seq[0],seq[-2]+1):
                    mapping[i]=seq[-1]+i-seq[0]
            names = re.findall(r'/HFT\d+',doc.xref_object(ref('Encoding')))
            paths = dict(re.findall(r'(/HFT\d+) (\d+) 0 R',doc.xref_object(ref('CharProcs'))))
            for i,c in mapping.items():
                ops = doc.xref_stream(int(paths[names[i]])).decode().split('d1')[1].split()
                assert ops.pop() == 'f'
                result[c] = ops
    return result

if __name__=='__main__':
    local, samples = map(Path,sys.argv[1:])
    print('face\tmatched\tmissing\tdifferent\textra')
    passed = True
    for index,name in enumerate(['HGGGT','HGGMJ','HGJGT']):
        actual = records(local/(name+'.rhf'))
        expected = reference(samples/f'out{index}.PDF')
        shared = actual.keys() & expected.keys()
        diff = sum(actual[c]!=expected[c] for c in shared)
        print(name,len(shared)-diff,len(expected)-len(shared),diff,len(actual)-len(shared),sep='\t')
        passed &= len(expected)==2350 and actual==expected
    sys.exit(0 if passed else 1)
