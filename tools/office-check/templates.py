"""Smoke-test fresh Office templates using independent OOXML readers.

Requires python-docx, openpyxl and python-pptx. Pass the directory
populated by KERNOVA_TEMPLATE_EXPORT. The files are never modified.
"""
import argparse
from pathlib import Path
import zipfile
from xml.etree import ElementTree

import docx
import openpyxl
import pptx


def check_chart_pdf(path, series):
    """Check the actual vector bars, including their order and relative heights."""
    import fitz

    with fitz.open(path) as pdf:
        assert len(pdf) == 1
        drawings = pdf[0].get_drawings()
    bars = []
    for data in series:
        ink = data.graphicalProperties.solidFill.srgbClr
        values = [point.v for point in data.val.numRef.numCache.pt]
        shapes = []
        for item in drawings:
            fill = item["fill"]
            if not fill or "".join(f"{round(v * 255):02X}" for v in fill) != ink:
                continue
            shapes.append(item["rect"])
        # The legend swatch is smaller than any of the four data bars.
        shapes.sort(key=lambda r: r.width * r.height, reverse=True)
        assert len(shapes) >= len(values), (ink, shapes)
        for r, value in zip(sorted(shapes[:len(values)], key=lambda r: r.x0), values):
            bars.append((r.x0, r.y1, r.height, value, ink))
    bars.sort()
    assert len(bars) == 8
    reference = bars[0][2] / bars[0][3]
    for i, (x, baseline, height, value, ink) in enumerate(bars):
        assert i == 0 or x > bars[i - 1][0]
        assert ink == bars[i % 2][-1] and ink != bars[i - 1][-1]
        assert abs(baseline - bars[0][1]) < 1
        assert abs(height - value * reference) < 1, (height, value, reference)
    print("Budget PDF shows all eight bars at the expected relative heights")


def check(folder, budget_pdf=None):
    for name in ("实验报告", "会议纪要"):
        document = docx.Document(folder / f"{name}.docx")
        assert name in document.paragraphs[0].text
        assert document.tables and len(document.tables[0].columns) == 4
        assert (folder / f"{name}.doc").read_bytes().startswith(bytes.fromhex("D0CF11E0A1B11AE1"))
        print(name, len(document.paragraphs), "paragraphs,", len(document.tables), "table(s)")

    path = folder / "月度预算.xlsx"
    book = openpyxl.load_workbook(path)
    sheet = book.active
    assert sheet["D3"].value == "=B3-C3"
    assert sheet["E3"].number_format == "0.0%"
    assert sum(len(sheet.conditional_formatting[r]) for r in sheet.conditional_formatting) == 2
    assert len(sheet._charts) == 1
    chart = sheet._charts[0]
    assert len(chart.series) == 2
    inks = {s.graphicalProperties.solidFill.srgbClr for s in chart.series}
    assert len(inks) == 2 and not inks.intersection({None, "FFFFFF"}), inks
    for series, column in zip(chart.series, "BC"):
        ref = series.val.numRef
        assert ref.f.endswith(f"${column}$2:${column}$5")
        values = [point.v for point in ref.numCache.pt]
        assert values == [sheet[f"{column}{n}"].value for n in range(2, 6)]
    cached = openpyxl.load_workbook(path, data_only=True).active
    assert cached["D6"].value == 1100 and cached["E3"].value == 1.2
    print("Budget chart, ranges, cached values and conditional formats agree")
    if budget_pdf:
        check_chart_pdf(budget_pdf, chart.series)

    path = folder / "项目周报.pptx"
    slides = pptx.Presentation(path).slides
    assert len(slides) == 4
    with zipfile.ZipFile(path) as package:
        for n, slide in enumerate(slides, 1):
            assert slide.notes_slide.notes_text_frame.text.strip()
            if n == 1:
                continue
            xml = ElementTree.fromstring(package.read(f"ppt/slides/slide{n}.xml"))
            ids = {str(s.shape_id) for s in slide.shapes}
            targets = xml.findall(".//{*}timing//{*}spTgt")
            assert targets and all(t.get("spid") in ids for t in targets)
            assert xml.find(".//{*}transition/{*}fade") is not None
    print("Four slides, speaker notes, transitions and animation targets verified")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("folder", type=Path)
    parser.add_argument("--budget-pdf", type=Path, help="Optional LibreOffice PDF (requires PyMuPDF)")
    args = parser.parse_args()
    check(args.folder, args.budget_pdf)
