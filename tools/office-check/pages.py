"""Exercise the real export pipeline with generated, non-personal specimens."""
import argparse
from io import BytesIO
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory

import fitz
from docx import Document
from docx.enum.section import WD_ORIENT
from docx.enum.text import WD_BREAK
from docx.oxml import OxmlElement
from docx.oxml.ns import qn
from docx.shared import Pt
from PIL import Image, ImageDraw

from visual import compare


def diagram(number):
    out = BytesIO()
    image = Image.new("RGB", (270, 126), "#eef4fb")
    draw = ImageDraw.Draw(image)
    for x in range(10, 260, 50):
        draw.rectangle((x, 12, x+37, 114), outline="#17335b", width=3)
        draw.line((x, number*14, x+37, 114-number*9), fill="#00775b", width=4)
    image.save(out, format="PNG")
    out.seek(0)
    return out


def columns(path):
    doc = Document()
    section = doc.sections[0]
    section.orientation = WD_ORIENT.LANDSCAPE
    section.page_width, section.page_height = Pt(1191), Pt(842)
    cols = section._sectPr.find(qn("w:cols"))
    cols.set(qn("w:num"), "2")
    cols.set(qn("w:space"), "360")
    for number in range(1, 5):
        if number in (2, 4):
            doc.add_paragraph().add_run().add_break(
                WD_BREAK.COLUMN if number == 2 else WD_BREAK.PAGE)
        doc.add_paragraph(f"图 {number}  Measurements")
        doc.add_picture(diagram(number), width=Pt(270))
    doc.save(path)


def check_widths(exe, folder):
    doc = Document()
    for width in (100, 50, 200):
        run = doc.add_paragraph().add_run("H")
        run.font.name = "DejaVu Sans"
        run.font.size = Pt(44)
        prop = OxmlElement("w:w")
        prop.set(qn("w:val"), str(width))
        run._r.get_or_add_rPr().append(prop)
    doc.save(folder / "widths.docx")
    subprocess.run([exe, "export-pdf", folder / "widths.docx", folder / "widths.pdf"],
                   check=True, timeout=180)
    with fitz.open(folder / "widths.pdf") as pdf:
        page = pdf[0]
        pix = page.get_pixmap(matrix=fitz.Matrix(2, 2), colorspace=fitz.csGRAY)
        ink = Image.frombytes("L", (pix.width, pix.height), pix.samples).point(
            [255] * 128 + [0] * 128)
        rows = []
        for y, drawn in enumerate(ink.getprojection()[1]):
            if drawn:
                if not rows or rows[-1][1] != y:
                    rows.append([y, y+1])
                else:
                    rows[-1][1] += 1
        if len(rows) != 3 or page.get_text().split() != ["H"] * 3:
            raise ValueError("Expected three searchable glyphs")
        widths = []
        for y1, y2 in rows:
            box = ink.crop((0, y1, ink.width, y2)).getbbox()
            widths.append(box[2] - box[0])
        for width, ratio in zip(widths, (1., .5, 2.)):
            if abs(width - ratio * widths[0]) > 2:
                raise ValueError(f"Ink width did not scale: {widths}")
        heights = [b - a for a, b in rows]
        if max(heights) - min(heights) > 2:
            raise ValueError(f"Ink height changed: {heights}")
        print("Glyph ink at 100%, 50%, 200%:", widths, "px")


def check_diagnostics(folder):
    # Same page count, same characters, same number of images.
    for n in range(3):
        with fitz.open() as doc:
            page = doc.new_page()
            offset = 6 if n == 1 else 0
            page.insert_image(fitz.Rect(100+offset, 50, 370+offset, 176),
                              stream=diagram(1).getvalue())
            page.insert_text((100, 220), "Line", fontsize=22, color=(n == 2, 0, 0))
            doc.save(folder / f"{n}.pdf")
    base = folder / "0.pdf"
    if compare(base, base):
        raise ValueError("Unchanged page failed")
    if not any("edge moved" in m for m in compare(base, folder / "1.pdf")):
        raise ValueError("Image shift missed")
    if not any("pixels" in m for m in compare(base, folder / "2.pdf")):
        raise ValueError("Color change missed")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    exe = parser.parse_args().binary.resolve(strict=True)
    with TemporaryDirectory() as directory:
        root = Path(directory)
        check_diagnostics(root)
        check_widths(exe, root)
        specimen = root / "columns.docx"
        columns(specimen)
        subprocess.run([sys.executable, "-B", Path(__file__).with_name("report.py"),
                        exe, specimen, "--landscape", "--images", "3,1"], check=True)
