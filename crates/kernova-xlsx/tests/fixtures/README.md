# Fixtures

- `libreoffice-sample.fods`: a flat OpenDocument spreadsheet written by
  hand: two sheets (`销售` and `Second Sheet`), Chinese text, formulas
  (arithmetic, SUM, AVERAGE, IF, VLOOKUP, CONCATENATE, LEN, a reference to
  another sheet, a division by zero), number formats (`#,##0.00`, `0.0%`,
  `yyyy-mm-dd`), a bold red 14 pt header on yellow with borders, a merged
  wrapped cell, column widths and row heights.
- `libreoffice-sample.xlsx`: that file converted by LibreOffice 7:
  `soffice --headless --convert-to xlsx libreoffice-sample.fods`.
