"""Regression cases for interrupted and retried character picker captures."""
import gzip
import tempfile
import unittest
from contextlib import redirect_stdout
from io import StringIO
from pathlib import Path
from checkpoint import build
from verify_cells import BASE, expected, verify

NATIVE = BASE.parent / 'native/Hanword2022Areas.inc'


class CaptureTest(unittest.TestCase):
    def test_resume(self):
        (t, i), (label, values) = next((k,v) for k,v in expected(NATIVE) if len(v[1]) == 512)
        prefix = f'{t} {i}'
        header = f'AREA {prefix} 512 {label}\n'
        def block(pos):
            return f'DATA {prefix} {pos} ' + ' '.join(f'{n:X}' for n in values[pos:pos+256]) + '\n'
        wrap = f'WRAP {prefix} {values[0]:X}\n'
        with tempfile.TemporaryDirectory() as tmp, redirect_stdout(StringIO()):
            dest = Path(tmp)
            first, second = dest/'first', dest/'second'
            first.write_text(header+block(0)+block(256).replace(f'{values[-1]:X}\n','FFFFFF\n')+wrap,encoding='utf8')
            build([first],dest,NATIVE)
            self.assertIn(f'{t}\t{i}\t256\n',(dest/'pending.tsv').read_text())
            second.write_text(header+block(256)+wrap,encoding='utf8')
            build([first,second],dest,NATIVE)
            saved = dest/'verified.gz'
            self.assertEqual(gzip.decompress(saved.read_bytes()).decode(),header+block(0)+block(256)+wrap)
            self.assertFalse(verify(saved,NATIVE,True))
            with self.assertRaises(ValueError):
                verify(saved,NATIVE)
            with self.assertRaises(ValueError):
                verify([saved,saved],NATIVE,True)


if __name__ == '__main__':
    unittest.main()
