"""Compare the three-line Hanword sample with the RenkuHWP print export."""
from pathlib import Path
import sys
import pymupdf as pdf


def compare(folder):
    with pdf.open(folder / "actual.PDF") as original, pdf.open(folder / "rendered.pdf") as output:
        if len(original) != 1 or len(output) != 1 or original[0].rect != output[0].rect:
            raise ValueError("Expected one page with matching paper size")
        print("dpi", "reference_ink", "export_ink", "binary_difference", "gray_difference", sep="\t")
        for doc in (original, output):
            text = "".join(chr(c[0]) for run in doc[0].get_texttrace() for c in run["chars"])
            if text != "가나다한글시험" * 3:
                raise ValueError("Missing or mismatched Unicode mapping")
        for dpi in (72, 96, 144, 300, 600):
            images = [doc[0].get_pixmap(dpi=dpi, colorspace=pdf.csGRAY).samples for doc in (original, output)]
            a, b = images
            if len(a) != len(b) or min(a) >= 128 or min(b) >= 128:
                raise ValueError("Missing text or inconsistent raster dimensions")
            if a == b:
                ink = sum(x < 128 for x in a)
                print(dpi, ink, ink, 0, 0, sep="\t")
                continue
            print(dpi, sum(x < 128 for x in a), sum(x < 128 for x in b),
                  sum((x < 128) != (y < 128) for x, y in zip(a, b)),
                  sum(x != y for x, y in zip(a, b)), sep="\t")


if __name__ == "__main__":
    compare(Path(sys.argv[1]))
