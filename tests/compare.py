"""Compare PDF printouts from before and after reopening an edited document."""
import sys
import pymupdf

with pymupdf.open(sys.argv[1]) as left, pymupdf.open(sys.argv[2]) as right:
    if not len(left) or len(left) != len(right):
        raise SystemExit("Page counts differ or no pages found")
    for i, (a,b) in enumerate(zip(left,right),1):
        if a.rect != b.rect or a.get_pixmap(dpi=288).samples != b.get_pixmap(dpi=288).samples:
            raise SystemExit(f"Page {i} differs")
    print(f"{len(left)} page(s) identical at 288 dpi")
