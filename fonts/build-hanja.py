"""Build the small Hanazono fallback from the Debian fonts-hanazono TTFs."""
from pathlib import Path
import sys
from fontTools import subset
from fontTools.ttLib import TTFont
from fontTools.merge import Merger
from tempfile import TemporaryDirectory

root=Path(__file__).resolve().parent
rows=(root.parent/"native/Hanword2022.tsv").read_text(encoding="utf8").split("\n")
chars={ord(row[5:]) for row in rows if "5318" <= row[:4] < "8000"}
missing=chars-set(TTFont(root/"hcr/HANBatang.ttf").getBestCmap())
with TemporaryDirectory() as tmp:
    files=[]
    for name in ("HanaMinB.ttf","HanaMinA.ttf"):
        font=TTFont(Path(sys.argv[1])/name)
        take=missing.intersection(font.getBestCmap())
        sub=subset.Subsetter()
        sub.populate(unicodes=take)
        sub.subset(font)
        files.append(str(Path(tmp)/name))
        font.save(files[-1])
    font=Merger().merge(files)
    for record in font["name"].names:
        if record.nameID in (1,3,4,6,16):
            record.string="RenkuHanja".encode(record.getEncoding())
    assert set(font.getBestCmap()) == missing
    font.save(root/"RenkuHanja.ttf")
    print(len(missing))
