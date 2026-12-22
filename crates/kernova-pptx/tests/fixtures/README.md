# Fixtures

- `python-pptx-sample.pptx`, `libreoffice-resaved.pptx`: a small deck made
  with python-pptx, and the same one opened and saved by LibreOffice.
- `rich.txt`: the parts of a PPTX file, each after a line `### name`,
  written by hand from the specifications (ECMA-376 and Microsoft's open
  ones). It has a bit of everything Kernova does not show: two masters,
  transitions in both forms, animations by paragraph, on a chart and on a
  click of a button, a chart, SmartArt, an embedded workbook with its old
  drawing, groups in groups, a connector, a shape of its own geometry,
  links to slides and to the web, a formula, a table with a style of its
  own, a film and a sound, comments in both forms, sections, custom shows,
  a slide zoom, a hidden slide, notes, tags, custom XML. Pictures and other
  binary parts are in hexadecimal. The Open XML SDK finds no error in it.
