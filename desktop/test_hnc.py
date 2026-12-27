import tempfile
from pathlib import Path
from unittest import TestCase, main
from zipfile import ZipFile
from hnc import extract, profile


class ProbeTests(TestCase):
    def test_mapping(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp)/"syllables-D000.hwpx"
            with ZipFile(path,"w") as z:
                z.writestr("Contents/section0.xml", """<sec><p><t>#343A[★] #4000[伽] #8861[가]</t></p>
                <p><t>#D3C5[ᄒ</t><t>ᆞᆫ] #D3C6[□] #D3C7[] </t></p></sec>""")
            self.assertEqual(dict(extract(path)),{0xD3C5:"ᄒᆞᆫ"})
            out=Path(tmp)/"test.rhc"
            (path.parent/"version.txt").write_text("13, 0, 0, 1",encoding="utf-8")
            profile(path.parent,out)
            self.assertEqual(out.read_text(encoding="utf-8"),"Hanword2024/1\nD3C5\tᄒᆞᆫ\n")

    def test_version(self):
        with tempfile.TemporaryDirectory() as tmp:
            folder=Path(tmp)
            (folder/"version.txt").write_text("12.0.0",encoding="utf-8")
            with self.assertRaisesRegex(ValueError,"2024"):
                profile(folder,folder/"test.rhc")

    def test_reject_unconverted(self):
        with tempfile.TemporaryDirectory() as tmp:
            path=Path(tmp)/"hanja-5318.hwpx"
            with ZipFile(path,"w") as z:
                z.writestr("Contents/section0.xml","<sec><p><t>#5318[甲]</t></p></sec>")
            with self.assertRaises(ValueError):
                list(extract(path))

if __name__=="__main__":
    main()
