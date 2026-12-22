#!/usr/bin/env python3
"""Asks LibreOffice for the answers of crates/kernova-sheet/tests/excel-answers.

    KERNOVA_ANSWERS=/tmp/cases.jsonl cargo test -p kernova-sheet \
        --test answers -- --ignored write_cases
    python3 tools/excel-answers/libreoffice.py /tmp/cases.jsonl [file.tsv ...]

Prints every case where LibreOffice gives something else than the answer or
than Kernova, and counts the rest. Needs openpyxl and soffice. LibreOffice
is not Excel: a difference is a question, not a mistake.
"""

import json
import math
import re
import subprocess
import sys
import tempfile
from pathlib import Path

import openpyxl
from openpyxl.worksheet.formula import ArrayFormula

BATCH = 150


def typed(text):
    """What typing `text` puts in a cell, as far as the cases need it."""
    if text.startswith("="):
        return text
    if text.startswith("'"):
        return text[1:]
    if text.upper() in ("TRUE", "FALSE"):
        return text.upper() == "TRUE"
    try:
        return float(text)
    except ValueError:
        return text


def array(text):
    """The rows of an array constant."""
    rows, quoted, item = [[]], False, ""

    def done(item):
        item = item.strip()
        if item.startswith('"'):
            return item[1:-1].replace('""', '"')
        return typed(item)

    for c in text.strip()[1:-1]:
        if c == '"':
            quoted = not quoted
        if c in ",;" and not quoted:
            rows[-1].append(done(item))
            item = ""
            if c == ";":
                rows.append([])
        else:
            item += c
    rows[-1].append(done(item))
    return rows


def size(answer):
    if not answer.startswith("{"):
        return 1, 1
    rows = array(answer)
    return len(rows), len(rows[0])


def write(cases, path):
    book = openpyxl.Workbook()
    book.remove(book.active)
    for i, case in enumerate(cases):
        sheet = book.create_sheet(f"c{i}")
        for at, text in case["cells"]:
            if text.startswith("{"):
                start = at.split(":")[0]
                top = sheet[start]
                for r, row in enumerate(array(text)):
                    for c, value in enumerate(row):
                        cell = sheet.cell(top.row + r, top.column + c)
                        cell.value = value
                        if isinstance(value, str) and value.startswith("#"):
                            cell.data_type = "e"
            else:
                value = typed(text)
                match = re.fullmatch(r"(\d{4})[-/](\d+)[-/](\d+)", text)
                if match:
                    value = f"=DATE({','.join(match.groups())})"
                sheet[at] = value
        rows, cols = size(case["answer"])
        rows, cols = max(rows, size(case["kernova"])[0]), max(cols, size(case["kernova"])[1])
        last = f"{openpyxl.utils.get_column_letter(26 + cols - 1)}{100 + rows - 1}"
        sheet["Z100"] = ArrayFormula(f"Z100:{last}", "=" + case["file_formula"])
    book.save(path)


def show(value):
    if value is None:
        return '""'
    if isinstance(value, bool):
        return "TRUE" if value else "FALSE"
    if isinstance(value, (int, float)):
        return repr(float(value))
    if hasattr(value, "isoformat"):
        from openpyxl.utils.datetime import to_excel

        return repr(float(to_excel(value)))
    text = str(value)
    if text.startswith("#"):
        return text
    return '"' + text.replace('"', '""') + '"'


def read(cases, path):
    book = openpyxl.load_workbook(path, data_only=True)
    answers = []
    for i, case in enumerate(cases):
        sheet = book[f"c{i}"]
        rows, cols = size(case["answer"])
        grid = [
            [show(sheet.cell(100 + r, 26 + c).value) for c in range(cols)]
            for r in range(rows)
        ]
        if rows == cols == 1:
            answers.append(grid[0][0])
        else:
            answers.append("{" + ";".join(",".join(row) for row in grid) + "}")
    return answers


def close(a, b):
    try:
        about = b.startswith("~")
        x, y = float(a), float(b.lstrip("~"))
    except ValueError:
        return a == b
    if about:
        mantissa, _, exponent = b.lstrip("~").lower().partition("e")
        places = len(mantissa.partition(".")[2])
        return abs(x - y) <= 0.51 * 10 ** (int(exponent or 0) - places)
    return math.isclose(x, y, rel_tol=5e-13, abs_tol=1e-13)


def same(a, b):
    if a.startswith("{") and b.startswith("{"):
        split = lambda t: re.findall(r'"(?:[^"]|"")*"|[^,;]+', t[1:-1])
        left, right = split(a), split(b)
        return len(left) == len(right) and all(map(close, left, right))
    return close(a, b)


def main():
    cases = [json.loads(line) for line in Path(sys.argv[1]).read_text().splitlines()]
    wanted = sys.argv[2:]
    if wanted:
        cases = [c for c in cases if c["place"].split(":")[0] in wanted]
    agreed = differ = unknown = 0
    with tempfile.TemporaryDirectory() as folder:
        folder = Path(folder)
        out = folder / "out"
        files = []
        for start in range(0, len(cases), BATCH):
            path = folder / f"b{start}.xlsx"
            write(cases[start : start + BATCH], path)
            files.append(str(path))
        subprocess.run(
            ["soffice", f"-env:UserInstallation=file://{folder}/profile", "--headless",
             "--convert-to", "xlsx", "--outdir", str(out), *files],
            check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
        )
        for start in range(0, len(cases), BATCH):
            batch = cases[start : start + BATCH]
            for case, given in zip(batch, read(batch, out / f"b{start}.xlsx")):
                if same(given, case["answer"]) and same(given, case["kernova"]):
                    agreed += 1
                    continue
                if "#NAME?" in given and "#NAME?" not in case["answer"]:
                    unknown += 1
                    continue
                differ += 1
                mark = "?" if case["open"] else ""
                print(f'{mark}{case["place"]}\t={case["formula"]}\n'
                      f'    answer {case["answer"]} ({case["source"]})\n'
                      f'    kernova {case["kernova"]}\n    libreoffice {given}')
    print(f"{agreed} agree, {differ} differ, "
          f"{unknown} use what LibreOffice does not have")


if __name__ == "__main__":
    main()
