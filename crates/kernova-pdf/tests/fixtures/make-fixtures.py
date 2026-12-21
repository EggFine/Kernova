#!/usr/bin/env python3
"""Makes the PDF fixtures of kernova-pdf's tests.

Needs LibreOffice (soffice), Pillow and ReportLab. Run it from anywhere:
    python3 make-fixtures.py crates/kernova-pdf/tests/fixtures
The PDFs differ from run to run only in their dates and ids.
"""
import subprocess, sys, os, shutil, tempfile
OUT = sys.argv[1]
WORK = tempfile.mkdtemp()

def fodt(body, title="", author="", subject=""):
    return f'''<?xml version="1.0" encoding="UTF-8"?>
<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
 xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0"
 xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"
 xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0"
 xmlns:svg="urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0"
 xmlns:dc="http://purl.org/dc/elements/1.1/"
 xmlns:meta="urn:oasis:names:tc:opendocument:xmlns:meta:1.0"
 office:version="1.3" office:mimetype="application/vnd.oasis.opendocument.text">
 <office:meta>
  <dc:title>{title}</dc:title>
  <meta:initial-creator>{author}</meta:initial-creator>
  <dc:creator>{author}</dc:creator>
  <dc:subject>{subject}</dc:subject>
 </office:meta>
 <office:font-face-decls>
  <style:font-face style:name="Liberation Serif" svg:font-family="&apos;Liberation Serif&apos;"/>
  <style:font-face style:name="WenQuanYi Zen Hei" svg:font-family="&apos;WenQuanYi Zen Hei&apos;"/>
 </office:font-face-decls>
 <office:styles>
  <style:default-style style:family="paragraph">
   <style:paragraph-properties fo:text-align="start"/>
   <style:text-properties style:font-name="Liberation Serif" fo:font-size="12pt"
     style:font-name-asian="WenQuanYi Zen Hei" style:font-size-asian="12pt"
     fo:language="en" fo:country="US" style:language-asian="zh" style:country-asian="CN"
     fo:hyphenate="false"/>
  </style:default-style>
  <style:style style:name="Standard" style:family="paragraph">
   <style:paragraph-properties fo:margin-bottom="0.2cm"/>
  </style:style>
 </office:styles>
 <office:automatic-styles>
  <style:style style:name="H" style:family="paragraph" style:parent-style-name="Standard">
   <style:paragraph-properties fo:margin-bottom="0.4cm"/>
   <style:text-properties fo:font-size="18pt" style:font-size-asian="18pt" fo:font-weight="bold" style:font-weight-asian="bold"/>
  </style:style>
  <style:style style:name="PB" style:family="paragraph" style:parent-style-name="Standard">
   <style:paragraph-properties fo:break-before="page"/>
  </style:style>
  <style:page-layout style:name="pm1">
   <style:page-layout-properties fo:page-width="21cm" fo:page-height="29.7cm" fo:margin-top="2cm" fo:margin-bottom="2cm" fo:margin-left="2.5cm" fo:margin-right="2.5cm"/>
  </style:page-layout>
 </office:automatic-styles>
 <office:master-styles>
  <style:master-page style:name="Standard" style:page-layout-name="pm1"/>
 </office:master-styles>
 <office:body><office:text>{body}</office:text></office:body>
</office:document>'''

zh1 = ("Kernova 是一个用 Rust 编写的文字处理程序，它的目标是在中文排版上做得和 Word 一样好。"
       "这一段文字足够长，会在页面上折成好几行，导入的时候这些行应当重新合成一个段落，"
       "而且中文的行与行之间不应该多出空格。最后一句话在这里结束。")
en1 = ("This English paragraph is long enough to wrap across several lines of the page. "
       "When the PDF is read back, the lines must be joined into a single paragraph again, "
       "with one space between the words that ended and started each line, and nothing lost at all.")
zh2 = "第二页的中文段落，用来检查分页以后的文字仍然按顺序读出，并且同样合成为一个段落，不会被拆散成很多行。"
en2 = "The second page begins with this paragraph, which is also long enough to wrap onto a second line of text here."

body = f'''
<text:h text:style-name="H" text:outline-level="1">第一章 概述</text:h>
<text:p text:style-name="Standard">{zh1}</text:p>
<text:p text:style-name="Standard">{en1}</text:p>
<text:p text:style-name="Standard">一、准备材料</text:p>
<text:p text:style-name="Standard">二、填写表格</text:p>
<text:p text:style-name="PB">{en2}</text:p>
<text:p text:style-name="Standard">{zh2}</text:p>
'''
src = os.path.join(WORK, "mixed.fodt")
open(src, "w", encoding="utf-8").write(fodt(body, "混合文档 Mixed", "张三", "PDF 导入测试"))

def convert(src, name, filt="pdf"):
    subprocess.run(["soffice", "--headless", "--convert-to", filt, "--outdir", WORK, src],
                   check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    base = os.path.splitext(os.path.basename(src))[0] + ".pdf"
    shutil.move(os.path.join(WORK, base), os.path.join(OUT, name))

convert(src, "libreoffice-mixed.pdf")
enc = 'pdf:writer_pdf_Export:{"EncryptFile":{"type":"boolean","value":"true"},"DocumentOpenPassword":{"type":"string","value":"secret"}}'
convert(src, "libreoffice-password.pdf", enc)
perm = 'pdf:writer_pdf_Export:{"RestrictPermissions":{"type":"boolean","value":"true"},"PermissionPassword":{"type":"string","value":"owner"},"Changes":{"type":"long","value":"0"}}'
convert(src, "libreoffice-permissions.pdf", perm)

# A scanned page: a picture of text, with no text in it.
from PIL import Image, ImageDraw
img = Image.new("L", (600, 400), 255)
d = ImageDraw.Draw(img)
for i in range(8):
    d.rectangle([40, 40 + i * 40, 560 - (i % 3) * 80, 60 + i * 40], fill=0)
png = os.path.join(WORK, "scan.png")
img.save(png)
subprocess.run(["soffice", "--headless", "--convert-to", "pdf:draw_pdf_Export", "--outdir", WORK, png],
               check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
shutil.move(os.path.join(WORK, "scan.pdf"), os.path.join(OUT, "libreoffice-scan.pdf"))



# Paragraphs told apart by first-line indents, a table and page numbers.
def indented():
    NS = '''xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
     xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0"
     xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"
     xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0"
     xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0"
     xmlns:svg="urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0"
     xmlns:dc="http://purl.org/dc/elements/1.1/"
     xmlns:meta="urn:oasis:names:tc:opendocument:xmlns:meta:1.0"'''
    paras = [
     "公文写作要求段落首行缩进两个字，段落之间没有额外的间距，文字两端对齐。这样一来，判断段落的结束就只能依靠首行的缩进和最后一行的长短，Kernova 需要正确地把这些行合成段落。",
     "第二段同样首行缩进两个字。为了让这一段也折成几行，这里多写一些内容：表格中的文字、页脚中的页码，都不应该混进正文的段落里面，而是各自成段或者被略去。",
     "第三段比较短，只有一行。",
     "第四段又是一个较长的段落，用来确认缩进的判断在连续的几个段落之间都能成立，而不会把相邻的两个段落合并在一起，也不会把一个段落拆成好几段。",
    ]
    body = "".join(f'<text:p text:style-name="Body">{p}</text:p>' for p in paras)
    cells = [["项目", "数量", "说明"], ["纸张", "200", "A4 复印纸"], ["笔", "50", "黑色签字笔"]]
    rows = "".join("<table:table-row>" + "".join(f'<table:table-cell office:value-type="string"><text:p>{c}</text:p></table:table-cell>' for c in r) + "</table:table-row>" for r in cells)
    table = f'<table:table table:name="T1"><table:table-column table:number-columns-repeated="3"/>{rows}</table:table>'
    body = body + '<text:p text:style-name="Body">下面是一张表格：</text:p>' + table + "".join(f'<text:p text:style-name="Body">{p}</text:p>' for p in paras[:2])
    doc = f'''<?xml version="1.0" encoding="UTF-8"?>
    <office:document {NS} office:version="1.3" office:mimetype="application/vnd.oasis.opendocument.text">
     <office:meta><dc:title>首行缩进</dc:title></office:meta>
     <office:font-face-decls>
      <style:font-face style:name="Liberation Serif" svg:font-family="&apos;Liberation Serif&apos;"/>
      <style:font-face style:name="WenQuanYi Zen Hei" svg:font-family="&apos;WenQuanYi Zen Hei&apos;"/>
     </office:font-face-decls>
     <office:styles>
      <style:default-style style:family="paragraph">
       <style:text-properties style:font-name="Liberation Serif" fo:font-size="12pt"
         style:font-name-asian="WenQuanYi Zen Hei" style:font-size-asian="12pt"
         fo:language="en" fo:country="US" style:language-asian="zh" style:country-asian="CN"/>
      </style:default-style>
     </office:styles>
     <office:automatic-styles>
      <style:style style:name="Body" style:family="paragraph">
       <style:paragraph-properties fo:text-align="justify" fo:text-indent="24pt" fo:margin-top="0" fo:margin-bottom="0"/>
      </style:style>
      <style:style style:name="Foot" style:family="paragraph"><style:paragraph-properties fo:text-align="center"/></style:style>
      <style:page-layout style:name="pm1">
       <style:page-layout-properties fo:page-width="14.8cm" fo:page-height="21cm" fo:margin-top="2cm" fo:margin-bottom="1.5cm" fo:margin-left="2cm" fo:margin-right="2cm"/>
       <style:footer-style><style:header-footer-properties fo:min-height="0.6cm" fo:margin-top="0.5cm"/></style:footer-style>
      </style:page-layout>
     </office:automatic-styles>
     <office:master-styles>
      <style:master-page style:name="Standard" style:page-layout-name="pm1">
       <style:footer><text:p text:style-name="Foot"><text:page-number text:select-page="current">1</text:page-number></text:p></style:footer>
      </style:master-page>
     </office:master-styles>
     <office:body><office:text>{body}</office:text></office:body>
    </office:document>'''
    src = os.path.join(WORK, "indent.fodt")
    open(src, "w", encoding="utf-8").write(doc)
    subprocess.run(["soffice", "--headless", "--convert-to", "pdf", "--outdir", WORK, src], check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    shutil.move(os.path.join(WORK, "indent.pdf"), os.path.join(OUT, "libreoffice-indented.pdf"))
    

# The same text, in two columns.
def columns():
    NS = '''xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
     xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0"
     xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"
     xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0"
     xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0"
     xmlns:svg="urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0"
     xmlns:dc="http://purl.org/dc/elements/1.1/"
     xmlns:meta="urn:oasis:names:tc:opendocument:xmlns:meta:1.0"'''
    paras = [
     "公文写作要求段落首行缩进两个字，段落之间没有额外的间距，文字两端对齐。这样一来，判断段落的结束就只能依靠首行的缩进和最后一行的长短，Kernova 需要正确地把这些行合成段落。",
     "第二段同样首行缩进两个字。为了让这一段也折成几行，这里多写一些内容：表格中的文字、页脚中的页码，都不应该混进正文的段落里面，而是各自成段或者被略去。",
     "第三段比较短，只有一行。",
     "第四段又是一个较长的段落，用来确认缩进的判断在连续的几个段落之间都能成立，而不会把相邻的两个段落合并在一起，也不会把一个段落拆成好几段。",
    ]
    body = "".join(f'<text:p text:style-name="Body">{p}</text:p>' for p in paras)
    cells = [["项目", "数量", "说明"], ["纸张", "200", "A4 复印纸"], ["笔", "50", "黑色签字笔"]]
    rows = "".join("<table:table-row>" + "".join(f'<table:table-cell office:value-type="string"><text:p>{c}</text:p></table:table-cell>' for c in r) + "</table:table-row>" for r in cells)
    table = f'<table:table table:name="T1"><table:table-column table:number-columns-repeated="3"/>{rows}</table:table>'
    body = body + '<text:p text:style-name="Body">下面是一张表格：</text:p>' + table + "".join(f'<text:p text:style-name="Body">{p}</text:p>' for p in paras[:2])
    doc = f'''<?xml version="1.0" encoding="UTF-8"?>
    <office:document {NS} office:version="1.3" office:mimetype="application/vnd.oasis.opendocument.text">
     <office:meta><dc:title>首行缩进</dc:title></office:meta>
     <office:font-face-decls>
      <style:font-face style:name="Liberation Serif" svg:font-family="&apos;Liberation Serif&apos;"/>
      <style:font-face style:name="WenQuanYi Zen Hei" svg:font-family="&apos;WenQuanYi Zen Hei&apos;"/>
     </office:font-face-decls>
     <office:styles>
      <style:default-style style:family="paragraph">
       <style:text-properties style:font-name="Liberation Serif" fo:font-size="12pt"
         style:font-name-asian="WenQuanYi Zen Hei" style:font-size-asian="12pt"
         fo:language="en" fo:country="US" style:language-asian="zh" style:country-asian="CN"/>
      </style:default-style>
     </office:styles>
     <office:automatic-styles>
      <style:style style:name="Body" style:family="paragraph">
       <style:paragraph-properties fo:text-align="justify" fo:text-indent="24pt" fo:margin-top="0" fo:margin-bottom="0"/>
      </style:style>
      <style:style style:name="Foot" style:family="paragraph"><style:paragraph-properties fo:text-align="center"/></style:style>
      <style:page-layout style:name="pm1">
       <style:page-layout-properties fo:page-width="21cm" fo:page-height="29.7cm" fo:margin-top="2cm" fo:margin-bottom="1.5cm" fo:margin-left="2cm" fo:margin-right="2cm"><style:columns fo:column-count="2" fo:column-gap="0.8cm"/></style:page-layout-properties>
       <style:footer-style><style:header-footer-properties fo:min-height="0.6cm" fo:margin-top="0.5cm"/></style:footer-style>
      </style:page-layout>
     </office:automatic-styles>
     <office:master-styles>
      <style:master-page style:name="Standard" style:page-layout-name="pm1">
       <style:footer><text:p text:style-name="Foot"><text:page-number text:select-page="current">1</text:page-number></text:p></style:footer>
      </style:master-page>
     </office:master-styles>
     <office:body><office:text>{body}</office:text></office:body>
    </office:document>'''
    doc = doc.replace("<office:text>", "<office:text>" + "".join(f'<text:p text:style-name="Body">{p}</text:p>' for p in paras*3))
    src = os.path.join(WORK, "cols.fodt")
    open(src, "w", encoding="utf-8").write(doc)
    subprocess.run(["soffice", "--headless", "--convert-to", "pdf", "--outdir", WORK, src], check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    shutil.move(os.path.join(WORK, "cols.pdf"), os.path.join(OUT, "libreoffice-two-columns.pdf"))
    

# Fonts that are not embedded: the standard 14 and a CID font with a predefined CMap.
def standard_fonts():
    from reportlab.pdfgen import canvas
    from reportlab.pdfbase import pdfmetrics
    from reportlab.pdfbase.cidfonts import UnicodeCIDFont
    pdfmetrics.registerFont(UnicodeCIDFont("STSong-Light"))
    c = canvas.Canvas(os.path.join(OUT, "reportlab-standard-fonts.pdf"), pagesize=(595, 842))
    c.setTitle("Standard fonts")
    c.setAuthor("Kernova")
    c.setFont("Helvetica-Bold", 20)
    c.drawString(72, 770, "Report on the inter-")
    c.setFont("Helvetica", 11)
    y = 740
    for line in ["The committee met to discuss the inter-",
                 "national agreement and the well-known",
                 "results of the survey, which were short."]:
        c.drawString(72, y, line); y -= 14
    y -= 16
    c.setFont("STSong-Light", 11)
    for line in ["这是用非嵌入的宋体写的中文段落，它跨越",
                 "了两行，导入后应当合成一段。"]:
        c.drawString(72, y, line); y -= 14
    c.showPage()
    c.save()
    

indented()
columns()
standard_fonts()
