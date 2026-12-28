"""Compare a private local report before and after forced conversion.

Only layout counts and differences are printed. Documents and rendered pages stay inside
a temporary directory. Do not attach private reports to public CI jobs.
"""
import argparse
from pathlib import Path
import subprocess
import tempfile
import unicodedata

import fitz

from visual import compare


def inspect(pdf):
    with fitz.open(pdf) as doc:
        pages = []
        content = []
        for page in doc:
            pages.append((round(page.rect.width), round(page.rect.height),
                          len(page.get_image_info())))
            content.extend(c for c in unicodedata.normalize("NFC", page.get_text())
                           if c.isalnum())
        return pages, "".join(content)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("binary", type=Path)
    parser.add_argument("report", type=Path)
    parser.add_argument("--cycles", type=int, choices=range(1, 21), default=3)
    parser.add_argument("--reference", type=Path, help="also check against an independent PDF")
    parser.add_argument("--images", help="expected number of images per page, e.g. 3,1")
    parser.add_argument("--landscape", action="store_true", help="require all pages landscape")
    args = parser.parse_args()
    exe = args.binary.resolve()
    original = args.report.resolve(strict=True)
    if original.suffix.lower() not in (".doc", ".docx"):
        parser.error("Supply a DOC or DOCX file")

    def run(mode, src, dest):
        subprocess.run([exe, mode, src, dest], check=True, timeout=300)
        if not dest.stat().st_size:
            raise RuntimeError("Empty output")
        return dest

    with tempfile.TemporaryDirectory() as work:
        base = Path(work)
        initial_pdf = run("export-pdf", original, base / "initial.pdf")
        initial = inspect(initial_pdf)
        print("Initial (width, height, image occurrences)", initial[0],
              "letters and digits", len(initial[1]))
        failures = []
        if args.images and args.images != ",".join(str(row[2]) for row in initial[0]):
            failures.append("Initial image distribution differs from the expected distribution")
        if args.landscape and any(width <= height for width, height, _ in initial[0]):
            failures.append("Expected landscape pages")
        if args.reference:
            failures.extend(f"reference: {e}" for e in compare(args.reference, initial_pdf))
        for ext in ("doc", "docx"):
            current = original
            for n in range(1, args.cycles + 1):
                stem = f"{ext}-{n}"
                native = run("convert", current, base / f"{stem}.knd")
                current = run("convert", native, base / f"{stem}.{ext}")
                printed = run("export-pdf", current, base / f"{stem}.pdf")
                result = inspect(printed)
                failures.extend(f"{stem}: {e}" for e in compare(initial_pdf, printed))
                print(stem, result[0], "letters and digits", len(result[1]))
                if initial[0] != result[0]:
                    failures.append(f"{stem} page size or image distribution changed")
                if initial[1] != result[1]:
                    failures.append(f"{stem} alphanumeric text or reading order changed")
        if failures:
            raise SystemExit("\n".join(failures))
        print("Page images, layout, picture bounds and alphanumeric text sequence match within tolerance.")


if __name__ == "__main__":
    main()
