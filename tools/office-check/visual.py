"""Compare printed pages locally. Diagnostics contain no document text or images."""
import argparse
import math
from pathlib import Path

import fitz
from PIL import Image, ImageChops


def _raster(page):
    # Aim for 96 dpi. Bound the allocation for nonstandard paper sizes.
    size = max(page.rect.width, page.rect.height)
    if not math.isfinite(size) or size <= 0:
        raise ValueError("Invalid page size")
    zoom = min(96 / 72, 2400 / size)
    pix = page.get_pixmap(matrix=fitz.Matrix(zoom, zoom), colorspace=fitz.csRGB,
                          alpha=False, annots=False)
    return Image.frombytes("RGB", (pix.width, pix.height), pix.samples)


def ink_difference(a, b):
    """Fraction of pixels with a visible change, globally and in the worst tile."""
    if a.size != b.size:
        return 1.0, 1.0
    bands = ImageChops.difference(a, b).split()
    delta = ImageChops.lighter(ImageChops.lighter(*bands[:2]), bands[2])
    mask = delta.point([0] * 24 + [255] * 232)
    if mask.getbbox() is None:
        return 0., 0.
    total = mask.histogram()[255] / (a.width * a.height)
    # Catch a dropped short line even on a nearly empty page. Avoid tiny
    # fragments at the edges that would exaggerate a single changed pixel.
    width, height = min(128, a.width), min(128, a.height)
    worst = 0
    for y in range(0, a.height, height):
        top = min(y, a.height - height)
        for x in range(0, a.width, width):
            left = min(x, a.width - width)
            area = mask.crop((left, top, left + width, top + height))
            worst = max(worst, area.histogram()[255])
    return total, worst / (width * height)


def compare(reference, candidate, *, page_limit=0.002, tile_limit=0.02, position_limit=1.0):
    """Compare PDFs one page at a time. Never write the contents to disk."""
    errors = []
    with fitz.open(reference) as before, fitz.open(candidate) as after:
        if len(before) != len(after):
            errors.append(f"page count {len(before)} -> {len(after)}")
        for index, (a, b) in enumerate(zip(before, after), 1):
            if max(abs(x-y) for x, y in zip(a.rect, b.rect)) > 0.25:
                errors.append(f"page {index}: page size changed")
                continue
            def boxes(page):
                return sorted((tuple(info["bbox"]) for info in page.get_image_info()),
                              key=lambda r: (round(r[1], 1), r[0]))
            old, new = boxes(a), boxes(b)
            if len(old) != len(new):
                errors.append(f"page {index}: images {len(old)} -> {len(new)}")
            else:
                for i, (r1, r2) in enumerate(zip(old, new), 1):
                    drift = max(abs(x-y) for x, y in zip(r1, r2))
                    if drift > position_limit:
                        errors.append(f"page {index}: image {i} edge moved by {drift:.2f} pt")
            page, tile = ink_difference(_raster(a), _raster(b))
            if page > page_limit or tile > tile_limit:
                errors.append(f"page {index}: changed pixels {page:.3%}, worst tile {tile:.3%}")
    return errors


def fraction(value):
    n = float(value)
    if 0 <= n <= 1:
        return n
    raise argparse.ArgumentTypeError("Expected a fraction in [0, 1]")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("reference", type=Path)
    parser.add_argument("candidate", type=Path)
    parser.add_argument("--page-limit", type=fraction, default=0.002)
    parser.add_argument("--tile-limit", type=fraction, default=0.02)
    parser.add_argument("--position-limit", type=float, default=1., help="image edges, points")
    args = parser.parse_args()
    if not math.isfinite(args.position_limit) or args.position_limit < 0:
        parser.error("Position limit must be non-negative and finite")
    errors = compare(**vars(args))
    if errors:
        raise SystemExit("\n".join(errors))
    print("Page geometry and visible differences are within tolerance.")


if __name__ == "__main__":
    main()
