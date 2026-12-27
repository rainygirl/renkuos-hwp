"""Ask the running Hanword bridge to check the modern Hangul block without saving glyphs."""
import struct
import urllib.request


def is_ks(c):
    lead, trail = chr(c).encode('cp949')
    return 0xb0 <= lead <= 0xc8 and 0xa1 <= trail <= 0xfe


def check(face):
    result = {}
    for start in range(0xac00, 0xd7a4, 128):
        codes = range(start, min(start + 128, 0xd7a4))
        body = str(face) + ' ' + ''.join(f'{c:04x}' for c in codes)
        with urllib.request.urlopen('http://127.0.0.1:8754/render', body.encode(), timeout=9) as response:
            data = response.read()
        while data:
            c, length = struct.unpack('<HH', data[:4])
            if c not in codes or c in result or length + 4 > len(data):
                raise ValueError(f'Invalid reply near U+{start:04X}')
            result[c] = length > 0
            data = data[4 + length:]
    if len(result) != 11172:
        raise ValueError('Missing syllables')
    return len(result), sum(result.values()), len(result) - sum(result.values()), sum(is_ks(c) != has for c, has in result.items())


if __name__ == '__main__':
    print('face', 'tested', 'outline', 'empty', 'ks_mismatch', sep='\t')
    for i, name in enumerate(('한양견고딕', '한양견명조', '한양중고딕')):
        print(name, *check(i), sep='\t', flush=True)
