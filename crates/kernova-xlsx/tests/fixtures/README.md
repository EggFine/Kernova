# Fixtures

- `libreoffice-sample.fods`: a flat OpenDocument spreadsheet written by
  hand: two sheets (`销售` and `Second Sheet`), Chinese text, formulas
  (arithmetic, SUM, AVERAGE, IF, VLOOKUP, CONCATENATE, LEN, a reference to
  another sheet, a division by zero), number formats (`#,##0.00`, `0.0%`,
  `yyyy-mm-dd`), a bold red 14 pt header on yellow with borders, a merged
  wrapped cell, column widths and row heights.
- `libreoffice-sample.xlsx`: that file converted by LibreOffice 7:
  `soffice --headless --convert-to xlsx libreoffice-sample.fods`.
- `rich.txt`: the parts of an XLSX file, each after a line `### name`,
  written by hand from the specifications (ECMA-376 and Microsoft's open
  ones). It has a bit of everything Kernova does not show: charts, a chart
  sheet, a picture, a text box, notes and threads, conditional formats and
  data validation in both forms, sparklines, a table, a pivot table,
  slicers, a timeline, links, protection, names, an array formula, a what-if
  table, an external link, custom properties. Pictures and other binary
  parts are in hexadecimal. The Open XML SDK finds no error in it.
