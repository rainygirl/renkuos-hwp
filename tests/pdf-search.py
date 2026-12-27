"""Check page geometry, extraction and search after exporting a PDF in QEMU."""
import argparse
from pathlib import Path

import pymupdf as pdf


def check(reference, exported, needle):
    with pdf.open(reference) as source, pdf.open(exported) as result:
        if len(source) != len(result):
            raise ValueError("page count changed")
        print("page", "nonspace_chars", "text_equal", "query", "hits", "reference_hits", sep="\t")
        total = 0
        for i, (a,b) in enumerate(zip(source, result), 1):
            text, actual = ["".join(p.get_text().split()) for p in (a,b)]
            expected, hits = [p.search_for(needle) for p in (a,b)]
            print(i, len(actual), text == actual, needle, len(hits), len(expected), sep="\t")
            if a.rect != b.rect or actual != text or len(hits) != len(expected):
                raise ValueError(f"page {i}: size, text or search results differ")
            for left, right in zip(expected, hits):
                if (left & right).is_empty:
                    raise ValueError(f"page {i}: hit is outside the reference location")
            total += len(hits)
        if not total:
            raise ValueError("query is absent in both documents")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("reference", type=Path)
    parser.add_argument("exported", type=Path)
    parser.add_argument("query")
    args = parser.parse_args()
    check(args.reference, args.exported, args.query)
