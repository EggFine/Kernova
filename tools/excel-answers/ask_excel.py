#!/usr/bin/env python3
"""Puts the open questions of crates/kernova-sheet/tests/excel-answers, the
lines that start with `?`, in a workbook for a real Excel to answer.

    KERNOVA_ANSWERS=/tmp/cases.jsonl cargo test -p kernova-sheet \
        --test answers -- --ignored write_cases
    python3 tools/excel-answers/ask_excel.py write /tmp/cases.jsonl ask.xlsx

Open ask.xlsx in Excel, press Ctrl+Alt+F9 and save it. Then

    python3 tools/excel-answers/ask_excel.py read /tmp/cases.jsonl ask.xlsx

prints what Excel says to each question. Needs openpyxl.
"""

import json
import sys
from pathlib import Path

from libreoffice import read, same, write

# Excel does not take these from a file, and would throw out others with
# them: they can only be typed.
BY_HAND = ("DMIN({", "RANK.EQ(2,{", "ERROR.TYPE(#BUSY!")


def main():
    if len(sys.argv) != 4 or sys.argv[1] not in ("write", "read"):
        sys.exit(__doc__)
    lines = Path(sys.argv[2]).read_text(encoding="utf-8").splitlines()
    cases = [case for case in map(json.loads, lines) if case["open"]]
    asked = [case for case in cases if not case["formula"].startswith(BY_HAND)]
    if sys.argv[1] == "write":
        write(asked, sys.argv[3])
        print(f"{len(asked)} questions, one to a sheet, answered in Z100")
        for case in cases:
            if case not in asked:
                print(f'to be typed by hand: ={case["formula"]}')
        return
    agreed = 0
    for case, given in zip(asked, read(asked, sys.argv[3])):
        if same(given, case["kernova"]):
            agreed += 1
            continue
        print(f'{case["place"]}\t={case["formula"]}\n'
              f'    kernova {case["kernova"]}\n    excel   {given}')
    print(f"{agreed} of {len(asked)} are as Kernova has them")


if __name__ == "__main__":
    main()
