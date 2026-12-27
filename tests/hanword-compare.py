"""Check the Windows Hanword 2022 reference set before comparing PDF exports."""
import argparse
from hashlib import sha256
from pathlib import Path
import subprocess
import sys
import tempfile

import pymupdf as pdf

HERE = Path(__file__).resolve().parent


def validate(root):
    version = (root / "version.txt").read_text(encoding="utf-8-sig")
    if version.strip().replace(" ", "").replace(",", ".") != "12.0.0.535":
        raise ValueError(f"Expected Hanword 12.0.0.535, got {version.strip()}")
    ids = set()
    for row in (HERE / "hanword-inputs-046.tsv").read_text().splitlines()[1:]:
        key, source_hash, pages, pixel_hash = row.split("\t")
        ids.add(key)
        if sha256((root / f"{key}.hwpx").read_bytes()).hexdigest() != source_hash:
            raise ValueError(f"{key}: HWPX differs from the reference input")
        digest = sha256()
        with pdf.open(root / f"{key}.pdf") as doc:
            if len(doc) != int(pages):
                raise ValueError(f"{key}: unexpected reference page count")
            for page in doc:
                digest.update(page.get_pixmap(dpi=72, alpha=False).samples)
        if digest.hexdigest() != pixel_hash:
            raise ValueError(f"{key}: reference raster differs, check fonts, PDF and PyMuPDF")
        if not (root / f"{key}.render.pdf").is_file():
            raise ValueError(f"{key}: missing RenkuHWP export")
    expected = {f"{key}{suffix}" for key in ids for suffix in (".pdf", ".render.pdf")}
    if {path.name for path in root.glob("*.pdf")} != expected:
        raise ValueError("Use a separate folder with one reference and one export per document")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("corpus", type=Path)
    parser.add_argument("reports", type=Path)
    args = parser.parse_args()
    validate(args.corpus)
    args.reports.mkdir(exist_ok=True, parents=True)
    with tempfile.TemporaryDirectory(dir=args.reports) as tmp:
        for script, name in (("press-origins", "origins"), ("press-compare", "press"),
                             ("press-details", "pages")):
            with (Path(tmp) / f"{name}-048.tsv").open("wb") as output:
                subprocess.run([sys.executable, HERE / (script + ".py"), args.corpus],
                               stdout=output, check=True)
        for path in Path(tmp).glob("*.tsv"):
            path.replace(args.reports / path.name)


if __name__ == "__main__":
    main()
