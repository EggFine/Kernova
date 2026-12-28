"""Count standard Office objects before and after a native-format round trip.

Use trusted, small OOXML specimens. Counts detect missing or duplicated objects,
not layout, values, behaviour or whether an object is editable in Office.
"""
import argparse
from collections import Counter
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory
from xml.etree import ElementTree
from zipfile import ZipFile


NATIVE = {".docx": ".knd", ".xlsx": ".kns", ".pptx": ".knp"}
OPEN = "http://schemas.openxmlformats.org/"
MS = "http://schemas.microsoft.com/office/"
ELEMENTS = {
    OPEN + "wordprocessingml/2006/main": "num lvl drawing",
    OPEN + "officeDocument/2006/math": "oMath f rad m nary",
    MS + "word/2010/wordprocessingGroup": "wgp",
    MS + "word/2010/wordprocessingShape": "wsp",
    OPEN + "spreadsheetml/2006/main":
        "f table pivotTableDefinition pivotCacheDefinition pivotCacheRecords "
        "conditionalFormatting dataBar colorScale iconSet",
    OPEN + "drawingml/2006/chart": "chart barChart lineChart areaChart pieChart trendline axId",
    OPEN + "drawingml/2006/main": "custGeom audioFile videoFile wavAudioFile",
    OPEN + "drawingml/2006/diagram": "relIds dataModel",
    OPEN + "presentationml/2006/main": "pRg animEffect cxnSp",
    MS + "powerpoint/2010/main": "media",
}
TAGS = {f"{{{uri}}}{name}" for uri, names in ELEMENTS.items() for name in names.split()}


def objects(path):
    counts = Counter()
    with ZipFile(path) as file:
        parts = [p for p in file.infolist() if p.filename.endswith(".xml")
                 and p.filename.startswith(("word/", "xl/", "ppt/"))]
        if sum(p.file_size for p in parts) > 128 * 1024**2:
            raise ValueError(f"{path.name}: use a smaller specimen (128 MiB of XML maximum)")
        for part in parts:
            with file.open(part) as stream:
                for _, node in ElementTree.iterparse(stream):
                    if node.tag in TAGS:
                        counts[node.tag] += 1
                    node.clear()
    return counts


def check(binary, source, folder, cycles):
    expected = objects(source)
    if not expected:
        raise ValueError(f"{source.name}: no recognised objects to check")
    ext = source.suffix.lower()
    current = source
    for number in range(1, cycles + 1):
        native = folder / f"{number}{NATIVE[ext]}"
        result = folder / f"{number}{ext}"
        for src, dest in [(current, native), (native, result)]:
            subprocess.run([binary, "convert", src, dest], check=True, timeout=300)
        actual = objects(result)
        if actual != expected:
            diff = [f"{tag}: {expected[tag]} -> {actual[tag]}"
                    for tag in sorted(actual.keys() | expected.keys())
                    if actual[tag] != expected[tag]]
            raise ValueError(f"{source.name}, cycle {number}: " + ", ".join(diff))
        current = result
    print(f"{source.name}: {cycles} cycles, {sum(expected.values())} tracked elements")


def run(args, folder):
    for index, source in enumerate(args.files, start=1):
        subdir = folder / f"{index:02d}"
        subdir.mkdir()
        check(args.binary.resolve(strict=True), source.resolve(strict=True), subdir, args.cycles)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("files", type=Path, nargs="+")
    parser.add_argument("--cycles", type=int, choices=range(1, 21), default=3)
    parser.add_argument("--keep", type=Path, help="Save all copies in a new directory")
    options = parser.parse_args()
    if any(p.suffix.lower() not in NATIVE for p in options.files):
        parser.error("Supply DOCX, XLSX or PPTX files")
    if options.keep:
        options.keep.mkdir(mode=0o700)
        run(options, options.keep)
    else:
        with TemporaryDirectory() as temp:
            run(options, Path(temp))
