"""Compare a directory of paired agency PDFs and RenkuHWP exports with PyMuPDF."""
from pathlib import Path
import sys
import pymupdf as pdf


def compare(original, rendered):
    with pdf.open(original) as a, pdf.open(rendered) as b:
        same_size = len(a) == len(b) and all(
            x.rect == y.rect for x, y in zip(a, b)
        )
        delta = samples = exact = 0
        for x, y in zip(a, b):
            if x.rect != y.rect:
                continue
            left = x.get_pixmap(colorspace=pdf.csRGB, alpha=False).samples
            right = y.get_pixmap(colorspace=pdf.csRGB, alpha=False).samples
            delta += sum(abs(i-j) for i, j in zip(left, right))
            samples += len(left)
            exact += left == right
        error = round(delta / samples, 2) if samples else None
        print(original.stem, len(a), len(b), same_size, exact, error, sep="\t")
        return same_size


if __name__ == "__main__":
    root = Path(sys.argv[1])
    print("id\treference\texport\tpage_sizes_equal\texact_pages\tmean_abs_rgb_72dpi")
    checks = []
    for original in sorted(root.glob("*.pdf")):
        if original.name.endswith(".render.pdf"):
            continue
        variants = [original.with_suffix(ext) for ext in
                    (".render.pdf", ".hwpx.render.pdf", ".hwp.render.pdf")]
        found = [path for path in variants if path.is_file()]
        if found:
            checks.append(compare(original, max(found, key=lambda path: path.stat().st_mtime_ns)))
    sys.exit(0 if checks and all(checks) else 1)
