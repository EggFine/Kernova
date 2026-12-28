//! Importing packages shaped like the output of Chinese-locale Microsoft
//! Word and WPS Office.

mod common;

use common::Docx;
use kernova_document::{
    Alignment, Color, Document, LineSpacing, ListDef, ListKind, Paragraph, StyleId, StyleKind,
    VerticalAlign, View,
};

/// `styles.xml` the way Chinese Word 2016 writes it: ids `a`, `1`, `2`,
/// English built-in names, theme fonts in the defaults.
const STYLES: &str = r#"
<w:docDefaults>
  <w:rPrDefault><w:rPr>
    <w:rFonts w:asciiTheme="minorHAnsi" w:eastAsiaTheme="minorEastAsia" w:hAnsiTheme="minorHAnsi" w:cstheme="minorBidi"/>
    <w:kern w:val="2"/><w:sz w:val="21"/><w:szCs w:val="22"/>
    <w:lang w:val="en-US" w:eastAsia="zh-CN" w:bidi="ar-SA"/>
  </w:rPr></w:rPrDefault>
  <w:pPrDefault/>
</w:docDefaults>
<w:latentStyles w:defLockedState="0" w:defUIPriority="99" w:defSemiHidden="0" w:defUnhideWhenUsed="0" w:defQFormat="0" w:count="376">
  <w:lsdException w:name="Normal" w:uiPriority="0" w:qFormat="1"/>
  <w:lsdException w:name="heading 1" w:uiPriority="9" w:qFormat="1"/>
</w:latentStyles>
<w:style w:type="paragraph" w:default="1" w:styleId="a">
  <w:name w:val="Normal"/><w:qFormat/>
  <w:pPr><w:widowControl w:val="0"/><w:jc w:val="both"/></w:pPr>
</w:style>
<w:style w:type="paragraph" w:styleId="1">
  <w:name w:val="heading 1"/><w:basedOn w:val="a"/><w:next w:val="a"/><w:link w:val="10"/>
  <w:uiPriority w:val="9"/><w:qFormat/>
  <w:pPr><w:keepNext/><w:keepLines/><w:numPr><w:numId w:val="4"/></w:numPr>
    <w:spacing w:before="340" w:after="330" w:line="578" w:lineRule="auto"/><w:outlineLvl w:val="0"/></w:pPr>
  <w:rPr><w:b/><w:bCs/><w:kern w:val="44"/><w:sz w:val="44"/><w:szCs w:val="44"/></w:rPr>
</w:style>
<w:style w:type="paragraph" w:styleId="2">
  <w:name w:val="heading 2"/><w:basedOn w:val="a"/><w:next w:val="a"/>
  <w:pPr><w:keepNext/><w:numPr><w:ilvl w:val="1"/><w:numId w:val="4"/></w:numPr>
    <w:spacing w:before="260" w:after="260" w:line="416" w:lineRule="auto"/><w:outlineLvl w:val="1"/></w:pPr>
  <w:rPr><w:rFonts w:asciiTheme="majorHAnsi" w:eastAsiaTheme="majorEastAsia" w:hAnsiTheme="majorHAnsi"/>
    <w:b/><w:sz w:val="32"/></w:rPr>
</w:style>
<w:style w:type="character" w:default="1" w:styleId="a0">
  <w:name w:val="Default Paragraph Font"/><w:uiPriority w:val="1"/><w:semiHidden/><w:unhideWhenUsed/>
</w:style>
<w:style w:type="table" w:default="1" w:styleId="a1">
  <w:name w:val="Normal Table"/><w:tblPr><w:tblInd w:w="0" w:type="dxa"/></w:tblPr>
</w:style>
<w:style w:type="numbering" w:default="1" w:styleId="a2"><w:name w:val="No List"/></w:style>
<w:style w:type="paragraph" w:styleId="a3">
  <w:name w:val="Title"/><w:basedOn w:val="a"/><w:next w:val="a"/><w:link w:val="a4"/>
  <w:pPr><w:spacing w:before="240" w:after="60"/><w:jc w:val="center"/><w:outlineLvl w:val="0"/></w:pPr>
  <w:rPr><w:rFonts w:ascii="Arial" w:eastAsia="黑体" w:hAnsi="Arial"/><w:b/><w:sz w:val="32"/></w:rPr>
</w:style>
<w:style w:type="character" w:customStyle="1" w:styleId="10">
  <w:name w:val="标题 1 字符"/><w:basedOn w:val="a0"/><w:link w:val="1"/>
  <w:rPr><w:b/><w:sz w:val="44"/></w:rPr>
</w:style>
<w:style w:type="character" w:styleId="a5">
  <w:name w:val="Hyperlink"/><w:basedOn w:val="a0"/><w:uiPriority w:val="99"/><w:unhideWhenUsed/>
  <w:rPr><w:color w:val="0563C1" w:themeColor="hyperlink"/><w:u w:val="single"/></w:rPr>
</w:style>
<w:style w:type="paragraph" w:styleId="a7">
  <w:name w:val="List Paragraph"/><w:basedOn w:val="a"/><w:uiPriority w:val="34"/><w:qFormat/>
  <w:pPr><w:ind w:firstLineChars="200" w:firstLine="420"/></w:pPr>
</w:style>
<w:style w:type="paragraph" w:styleId="a9">
  <w:name w:val="Quote"/><w:basedOn w:val="a"/><w:next w:val="a"/>
  <w:pPr><w:spacing w:before="200" w:after="160"/><w:ind w:left="864" w:right="864"/><w:jc w:val="center"/></w:pPr>
  <w:rPr><w:i/><w:iCs/><w:color w:val="404040" w:themeColor="text1" w:themeTint="BF"/></w:rPr>
</w:style>
<w:style w:type="paragraph" w:customStyle="1" w:styleId="ab">
  <w:name w:val="公文正文"/><w:basedOn w:val="a"/><w:qFormat/>
  <w:pPr><w:spacing w:line="560" w:lineRule="exact"/><w:ind w:firstLineChars="200" w:firstLine="640"/></w:pPr>
  <w:rPr><w:rFonts w:ascii="Times New Roman" w:eastAsia="仿宋_GB2312" w:hAnsi="Times New Roman"/><w:sz w:val="32"/></w:rPr>
</w:style>
"#;

const NUMBERING: &str = r#"
<w:abstractNum w:abstractNumId="0" w15:restartNumberingAfterBreak="0" xmlns:w15="http://schemas.microsoft.com/office/word/2012/wordml">
  <w:nsid w:val="1A2B3C4D"/><w:multiLevelType w:val="hybridMultilevel"/><w:tmpl w:val="0409000F"/>
  <w:lvl w:ilvl="0" w:tplc="04090001"><w:start w:val="1"/><w:numFmt w:val="bullet"/><w:lvlText w:val=""/><w:lvlJc w:val="left"/>
    <w:pPr><w:ind w:left="420" w:hanging="420"/></w:pPr><w:rPr><w:rFonts w:ascii="Wingdings" w:hAnsi="Wingdings" w:hint="default"/></w:rPr></w:lvl>
  <w:lvl w:ilvl="1" w:tplc="04090003"><w:start w:val="1"/><w:numFmt w:val="bullet"/><w:lvlText w:val=""/><w:lvlJc w:val="left"/>
    <w:pPr><w:ind w:left="840" w:hanging="420"/></w:pPr></w:lvl>
</w:abstractNum>
<w:abstractNum w:abstractNumId="1">
  <w:nsid w:val="2B3C4D5E"/><w:multiLevelType w:val="hybridMultilevel"/>
  <w:lvl w:ilvl="0"><w:start w:val="1"/><w:numFmt w:val="chineseCounting"/><w:lvlText w:val="%1、"/><w:lvlJc w:val="left"/></w:lvl>
  <w:lvl w:ilvl="1"><w:start w:val="1"/><w:numFmt w:val="decimal"/><w:lvlText w:val="(%2)"/><w:lvlJc w:val="left"/></w:lvl>
</w:abstractNum>
<w:abstractNum w:abstractNumId="2">
  <w:nsid w:val="3C4D5E6F"/><w:multiLevelType w:val="multilevel"/>
  <w:lvl w:ilvl="0"><w:start w:val="1"/><w:numFmt w:val="chineseCounting"/><w:pStyle w:val="1"/><w:lvlText w:val="%1、"/></w:lvl>
  <w:lvl w:ilvl="1"><w:start w:val="1"/><w:numFmt w:val="decimal"/><w:pStyle w:val="2"/><w:lvlText w:val="%1.%2"/></w:lvl>
</w:abstractNum>
<w:num w:numId="1"><w:abstractNumId w:val="0"/></w:num>
<w:num w:numId="2"><w:abstractNumId w:val="1"/></w:num>
<w:num w:numId="3"><w:abstractNumId w:val="1"/><w:lvlOverride w:ilvl="0"><w:startOverride w:val="3"/></w:lvlOverride></w:num>
<w:num w:numId="4"><w:abstractNumId w:val="2"/></w:num>
<w:num w:numId="5"><w:abstractNumId w:val="1"/></w:num>
"#;

const RELS: &str = r#"<Relationship Id="rId8" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink" Target="https://www.example.com/?a=1&amp;b=2" TargetMode="External"/><Relationship Id="rId9" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/header" Target="header1.xml"/><Relationship Id="rId4" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/settings" Target="settings.xml"/><Relationship Id="rId7" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/theme" Target="theme/theme1.xml"/>"#;

const CORE: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<cp:coreProperties xmlns:cp="http://schemas.openxmlformats.org/package/2006/metadata/core-properties" xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:dcterms="http://purl.org/dc/terms/" xmlns:dcmitype="http://purl.org/dc/dcmitype/" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance"><dc:title>关于开展年度工作的通知</dc:title><dc:subject>工作安排</dc:subject><dc:creator>张三</dc:creator><cp:keywords>通知;年度</cp:keywords><dc:description>测试文档</dc:description><cp:lastModifiedBy>李四</cp:lastModifiedBy><cp:revision>3</cp:revision><dcterms:created xsi:type="dcterms:W3CDTF">2024-01-01T00:00:00Z</dcterms:created></cp:coreProperties>"#;

const BODY: &str = r#"
<w:p w:rsidR="00A1" w:rsidRDefault="00A1"><w:pPr><w:pStyle w:val="a3"/></w:pPr>
  <w:bookmarkStart w:id="0" w:name="_Toc1"/><w:r><w:rPr><w:rFonts w:hint="eastAsia"/></w:rPr><w:t>关于开展年度工作的通知</w:t></w:r><w:bookmarkEnd w:id="0"/></w:p>
<w:p><w:pPr><w:pStyle w:val="1"/></w:pPr><w:r><w:rPr><w:rFonts w:hint="eastAsia"/></w:rPr><w:t>总体</w:t></w:r><w:proofErr w:type="spellStart"/><w:r><w:lastRenderedPageBreak/><w:t>要求</w:t></w:r><w:proofErr w:type="spellEnd"/></w:p>
<w:p><w:pPr><w:ind w:firstLineChars="200" w:firstLine="420"/></w:pPr>
  <w:r><w:t xml:space="preserve">普通文字 </w:t></w:r>
  <w:r><w:rPr><w:b/><w:bCs/></w:rPr><w:t>加粗</w:t></w:r>
  <w:r><w:rPr><w:i/></w:rPr><w:t>倾斜</w:t></w:r>
  <w:r><w:rPr><w:b w:val="0"/></w:rPr><w:t>不加粗</w:t></w:r>
  <w:r><w:rPr><w:rFonts w:ascii="Times New Roman" w:eastAsia="仿宋_GB2312" w:hAnsi="Times New Roman"/><w:color w:val="FF0000"/><w:sz w:val="32"/><w:szCs w:val="32"/><w:highlight w:val="yellow"/><w:u w:val="single"/></w:rPr><w:t>三号仿宋</w:t></w:r>
  <w:r><w:rPr><w:dstrike/><w:color w:val="auto"/><w:shd w:val="clear" w:color="auto" w:fill="D9D9D9"/><w:vertAlign w:val="superscript"/></w:rPr><w:t>上标</w:t></w:r>
  <w:r><w:rPr><w:u w:val="none"/><w:strike w:val="off"/></w:rPr><w:t>无</w:t></w:r>
</w:p>
<w:p><w:r><w:t xml:space="preserve">链接：</w:t></w:r>
  <w:hyperlink r:id="rId8" w:history="1"><w:r w:rsidRPr="00B2"><w:rPr><w:rStyle w:val="a5"/></w:rPr><w:t>示例网站</w:t></w:r></w:hyperlink>
  <w:r><w:t xml:space="preserve"> 和 </w:t></w:r>
  <w:hyperlink w:anchor="_Toc1" w:history="1"><w:r><w:rPr><w:rStyle w:val="a5"/></w:rPr><w:t>目录</w:t></w:r></w:hyperlink>
  <w:hyperlink r:id="rIdMissing"><w:r><w:t>断链</w:t></w:r></w:hyperlink>
</w:p>
<w:p>
  <w:r><w:fldChar w:fldCharType="begin"/></w:r>
  <w:r><w:instrText xml:space="preserve"> HYPERLINK "https://www.gov.cn/" \o "</w:instrText></w:r>
  <w:r><w:instrText>政府网"</w:instrText></w:r>
  <w:r><w:fldChar w:fldCharType="separate"/></w:r>
  <w:r><w:rPr><w:rStyle w:val="a5"/></w:rPr><w:t>中国政府网</w:t></w:r>
  <w:r><w:fldChar w:fldCharType="end"/></w:r>
  <w:r><w:t xml:space="preserve">，日期：</w:t></w:r>
  <w:fldSimple w:instr=" DATE \@ &quot;yyyy年M月d日&quot; "><w:r><w:t>2024年1月1日</w:t></w:r></w:fldSimple>
  <w:r><w:t>，页码</w:t></w:r>
  <w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText>PAGE</w:instrText></w:r>
  <w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText>NESTED</w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>嵌套结果</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r>
  <w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>5</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r>
</w:p>
<w:p><w:r><w:t>修订：</w:t></w:r>
  <w:ins w:id="1" w:author="张三" w:date="2024-01-01T00:00:00Z"><w:r><w:t>新增</w:t></w:r></w:ins>
  <w:del w:id="2" w:author="张三" w:date="2024-01-01T00:00:00Z"><w:r><w:delText>删除</w:delText></w:r></w:del>
  <w:moveFrom w:id="3" w:author="x"><w:r><w:t>移走</w:t></w:r></w:moveFrom>
</w:p>
<w:tbl><w:tblPr><w:tblStyle w:val="a8"/><w:tblW w:w="0" w:type="auto"/></w:tblPr><w:tblGrid><w:gridCol w:w="4148"/><w:gridCol w:w="4148"/></w:tblGrid>
  <w:tr><w:tc><w:tcPr><w:tcW w:w="4148" w:type="dxa"/></w:tcPr><w:p><w:r><w:t>姓名</w:t></w:r></w:p></w:tc>
        <w:tc><w:p><w:r><w:t>年龄</w:t></w:r></w:p></w:tc></w:tr>
  <w:tr><w:tc><w:p><w:r><w:t>张三</w:t></w:r></w:p></w:tc>
        <w:tc><w:tbl><w:tr><w:tc><w:p><w:r><w:t>嵌套</w:t></w:r></w:p></w:tc></w:tr></w:tbl><w:p><w:r><w:t>30</w:t></w:r></w:p></w:tc></w:tr>
</w:tbl>
<w:p><w:pPr><w:jc w:val="center"/></w:pPr><w:r><w:drawing><wp:inline distT="0" distB="0" distL="0" distR="0"><wp:extent cx="100" cy="100"/><wp:docPr id="1" name="图片 1"/><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:pic><pic:nvPicPr><pic:cNvPr id="0" name="1.png"/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill><a:blip r:embed="rId10"/></pic:blipFill><pic:spPr/></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r>
  <w:r><mc:AlternateContent><mc:Choice Requires="wps"><w:drawing/></mc:Choice><mc:Fallback><w:pict><v:shape/></w:pict></mc:Fallback></mc:AlternateContent></w:r>
  <w:r><w:t>图1</w:t></w:r></w:p>
<w:p><w:r><w:br w:type="page"/></w:r></w:p>
<w:p><w:pPr><w:numPr><w:ilvl w:val="0"/><w:numId w:val="1"/></w:numPr><w:ind w:left="420" w:firstLineChars="0" w:hanging="420"/></w:pPr><w:r><w:t>项目一</w:t></w:r></w:p>
<w:p><w:pPr><w:numPr><w:ilvl w:val="1"/><w:numId w:val="1"/></w:numPr></w:pPr><w:r><w:t>子项目</w:t></w:r></w:p>
<w:p><w:pPr><w:pStyle w:val="a7"/><w:numPr><w:ilvl w:val="0"/><w:numId w:val="2"/></w:numPr></w:pPr><w:r><w:t>第一条</w:t></w:r></w:p>
<w:p><w:pPr><w:pStyle w:val="a7"/><w:numPr><w:ilvl w:val="0"/><w:numId w:val="5"/></w:numPr></w:pPr><w:r><w:t>第二条</w:t></w:r></w:p>
<w:p><w:pPr><w:numPr><w:ilvl w:val="0"/><w:numId w:val="3"/></w:numPr></w:pPr><w:r><w:t>从三开始</w:t></w:r></w:p>
<w:p><w:pPr><w:numPr><w:ilvl w:val="0"/><w:numId w:val="0"/></w:numPr></w:pPr><w:r><w:t>不是列表</w:t></w:r></w:p>
<w:p><w:pPr><w:numPr><w:numId w:val="99"/></w:numPr></w:pPr><w:r><w:t>未知列表</w:t></w:r></w:p>
<w:p><w:pPr><w:sectPr><w:headerReference w:type="default" r:id="rId9"/><w:pgSz w:w="16838" w:h="11906" w:orient="landscape"/><w:pgMar w:top="1800" w:right="1440" w:bottom="1800" w:left="1440" w:header="851" w:footer="992" w:gutter="0"/></w:sectPr></w:pPr><w:r><w:t>第一节结束</w:t></w:r></w:p>
<w:p><w:pPr><w:pStyle w:val="2"/></w:pPr><w:r><w:t>具体措施</w:t></w:r></w:p>
<w:p><w:pPr><w:pStyle w:val="1"/><w:numPr><w:ilvl w:val="0"/><w:numId w:val="0"/></w:numPr></w:pPr><w:r><w:t>不编号的标题</w:t></w:r></w:p>
<w:p><w:pPr><w:pStyle w:val="ab"/><w:spacing w:beforeLines="50" w:before="156"/></w:pPr><w:smartTag w:uri="urn:schemas-microsoft-com:office:smarttags" w:element="chsdate"><w:r><w:t>智能</w:t></w:r></w:smartTag><w:sdt><w:sdtPr><w:alias w:val="控件"/></w:sdtPr><w:sdtContent><w:r><w:t>内容控件</w:t></w:r></w:sdtContent></w:sdt><w:customXml w:element="x"><w:r><w:t>自定义</w:t></w:r></w:customXml></w:p>
<w:sdt><w:sdtPr/><w:sdtContent><w:p><w:r><w:t>块级控件</w:t></w:r></w:p></w:sdtContent></w:sdt>
<w:p><w:r><w:t>甲</w:t><w:tab/><w:t>乙</w:t><w:br/><w:t>丙</w:t><w:cr/><w:t>丁</w:t><w:noBreakHyphen/><w:softHyphen/><w:t>戊</w:t><w:sym w:font="Wingdings" w:char="F0FC"/></w:r></w:p>
<w:p><w:r><w:t xml:space="preserve">公式 </w:t></w:r><m:oMath><m:r><m:t>x=1</m:t></m:r></m:oMath>
  <w:r><w:rPr><w:vertAlign w:val="superscript"/></w:rPr><w:footnoteReference w:id="1"/></w:r>
  <w:commentRangeStart w:id="0"/><w:r><w:t>批注</w:t></w:r><w:commentRangeEnd w:id="0"/><w:r><w:commentReference w:id="0"/></w:r>
  <w:r><w:rPr><w:vanish/></w:rPr><w:t>隐藏文字</w:t></w:r>
  <w:r><w:object><v:shape/></w:object></w:r>
</w:p>
<w:p><w:pPr><w:pStyle w:val="unknown-style"/><w:jc w:val="distribute"/><w:spacing w:line="0"/></w:pPr><w:r><w:rPr><w:rStyle w:val="1"/></w:rPr><w:t>未知样式</w:t></w:r></w:p>
<w:p><w:pPr><w:pStyle w:val="a9"/></w:pPr><w:r><w:t>引用</w:t></w:r></w:p>
<w:sectPr w:rsidR="00A1"><w:footerReference w:type="default" r:id="rId9"/><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1440" w:right="1800" w:bottom="1440" w:left="1800" w:header="851" w:footer="992" w:gutter="0"/><w:cols w:space="425"/><w:docGrid w:type="lines" w:linePitch="312"/></w:sectPr>
"#;

fn import() -> kernova_document::Imported {
    let bytes = Docx {
        body: BODY,
        styles: Some(STYLES),
        numbering: Some(NUMBERING),
        extra_rels: RELS,
        core: Some(CORE),
    }
    .build();
    kernova_docx::import(&bytes).expect("the package imports")
}

fn paragraph<'a>(doc: &'a Document, text: &str) -> &'a Paragraph {
    doc.paragraphs()
        .map(|(_, p)| p)
        .find(|p| p.text() == text)
        .unwrap_or_else(|| panic!("no paragraph {text:?} in {:?}", doc.plain_text()))
}

fn run<'a>(p: &'a Paragraph, text: &str) -> &'a kernova_document::Run {
    p.runs
        .iter()
        .find(|run| run.text == text)
        .unwrap_or_else(|| panic!("no run {text:?} in {:?}", p.runs))
}

#[test]
fn text_in_reading_order() {
    let doc = import().document;
    let texts: Vec<String> = doc.paragraphs().map(|(_, p)| p.text()).collect();
    assert_eq!(
        texts,
        [
            "关于开展年度工作的通知",
            "总体要求",
            "普通文字 加粗倾斜不加粗三号仿宋上标无",
            "链接：示例网站 和 目录断链",
            "中国政府网，日期：2024年1月1日，页码\u{fffc}",
            "修订：新增删除移走",
            "姓名",
            "年龄",
            "张三",
            "嵌套",
            "30",
            // The card for a picture that is not in the file.
            "\u{fffc}图1",
            "\u{c}",
            "项目一",
            "子项目",
            "第一条",
            "第二条",
            "从三开始",
            "不是列表",
            "未知列表",
            "第一节结束",
            "具体措施",
            "不编号的标题",
            "智能内容控件自定义",
            "块级控件",
            "甲\t乙\n丙\n丁-戊\u{F0FC}",
            "公式 x=1\u{fffc}批注隐藏文字\u{fffc}",
            "未知样式",
            "引用",
        ]
    );
}

#[test]
fn warnings_are_reported_once_each() {
    let warnings = import().warnings;
    let mut unique = warnings.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(unique.len(), warnings.len(), "{warnings:#?}");
    // What only shows as a card says so itself.
    for expected in ["表格", "页眉", "隐藏文字"] {
        assert!(
            warnings.iter().any(|w| w.contains(expected)),
            "no warning about {expected}: {warnings:#?}"
        );
    }
    assert_eq!(warnings.len(), 3, "{warnings:#?}");
}

#[test]
fn styles_map_to_builtin_ids() {
    let doc = import().document;
    let styles = doc.styles();
    let normal = styles.get(&StyleId::NORMAL).unwrap();
    assert_eq!(normal.name, "Normal");
    assert_eq!(normal.paragraph.alignment, Some(Alignment::Justify));
    // Off, as it is in Kernova unless a style turns it on.
    assert_eq!(normal.paragraph.widow_control, None);
    // From the document defaults, with theme fonts ignored.
    assert_eq!(normal.run.font_size, Some(10.5));
    assert_eq!(normal.run.font_family, None);
    assert_eq!(
        normal.paragraph.line_spacing,
        Some(LineSpacing::Multiple(1.0))
    );

    let h1 = styles.get(&StyleId::heading(1)).unwrap();
    assert_eq!(h1.name, "Heading 1");
    assert_eq!(h1.based_on, Some(StyleId::NORMAL));
    assert_eq!(h1.next, Some(StyleId::NORMAL));
    assert_eq!(h1.outline_level, Some(0));
    assert_eq!(h1.run.bold, Some(true));
    assert_eq!(h1.run.font_size, Some(22.0));
    assert_eq!(h1.paragraph.keep_with_next, Some(true));
    assert_eq!(h1.paragraph.keep_lines, Some(true));
    assert_eq!(h1.paragraph.space_before, Some(17.0));
    assert_eq!(h1.paragraph.space_after, Some(16.5));
    let h2 = styles.get(&StyleId::heading(2)).unwrap();
    assert_eq!(h2.outline_level, Some(1));
    assert_eq!(h2.run.font_family, None);

    let title = styles.get(&StyleId::TITLE).unwrap();
    assert_eq!(title.paragraph.alignment, Some(Alignment::Center));
    assert_eq!(title.run.font_family.as_deref(), Some("Arial"));
    assert_eq!(title.run.font_family_east_asia.as_deref(), Some("黑体"));
    let quote = styles.get(&StyleId::QUOTE).unwrap();
    assert_eq!(quote.run.italic, Some(true));
    assert_eq!(quote.paragraph.indent_left, Some(43.2));

    let link = styles.get(&StyleId::HYPERLINK).unwrap();
    assert_eq!(link.kind, StyleKind::Character);
    assert_eq!(link.run.color, Some(Color::rgb(0x05, 0x63, 0xC1)));
    assert_eq!(link.run.underline, Some(true));
    assert_eq!(link.based_on, None);

    let heading_char = styles.get(&StyleId::new("10")).unwrap();
    assert_eq!(heading_char.kind, StyleKind::Character);
    assert_eq!(heading_char.name, "标题 1 字符");

    let list_paragraph = styles.get(&StyleId::new("a7")).unwrap();
    assert_eq!(list_paragraph.name, "List Paragraph");
    assert_eq!(list_paragraph.paragraph.first_line_indent, Some(21.0));
    let body = styles.get(&StyleId::new("ab")).unwrap();
    assert_eq!(body.name, "公文正文");
    assert_eq!(body.paragraph.first_line_indent, Some(32.0));
    assert_eq!(body.paragraph.line_spacing, Some(LineSpacing::Exact(28.0)));
    assert_eq!(
        body.run.font_family_east_asia.as_deref(),
        Some("仿宋_GB2312")
    );

    for skipped in ["a", "1", "2", "a0", "a1", "a2", "a3", "a5", "a9"] {
        assert!(styles.get(&StyleId::new(skipped)).is_none(), "{skipped}");
    }
}

#[test]
fn paragraph_and_run_formatting() {
    let doc = import().document;
    let title = paragraph(&doc, "关于开展年度工作的通知");
    assert_eq!(title.style, StyleId::TITLE);
    let heading = paragraph(&doc, "总体要求");
    assert_eq!(heading.style, StyleId::heading(1));
    assert_eq!(heading.runs.len(), 1);

    let body = paragraph(&doc, "普通文字 加粗倾斜不加粗三号仿宋上标无");
    assert_eq!(body.style, StyleId::NORMAL);
    assert_eq!(body.props.first_line_indent, Some(21.0));
    assert_eq!(run(body, "加粗").props.bold, Some(true));
    assert_eq!(run(body, "倾斜").props.italic, Some(true));
    assert_eq!(run(body, "不加粗").props.bold, Some(false));
    let big = &run(body, "三号仿宋").props;
    assert_eq!(big.font_family.as_deref(), Some("Times New Roman"));
    assert_eq!(big.font_family_east_asia.as_deref(), Some("仿宋_GB2312"));
    assert_eq!(big.font_size, Some(16.0));
    assert_eq!(big.color, Some(Color::rgb(0xFF, 0, 0)));
    assert_eq!(big.highlight, Some(Color::rgb(0xFF, 0xFF, 0)));
    assert_eq!(big.underline, Some(true));
    let sup = &run(body, "上标").props;
    assert_eq!(sup.strikethrough, Some(true));
    assert_eq!(sup.color, None);
    assert_eq!(sup.highlight, Some(Color::rgb(0xD9, 0xD9, 0xD9)));
    assert_eq!(sup.vertical_align, Some(VerticalAlign::Superscript));
    let none = &run(body, "无").props;
    assert_eq!(none.underline, Some(false));
    assert_eq!(none.strikethrough, Some(false));

    let picture = paragraph(&doc, "\u{fffc}图1");
    assert_eq!(picture.props.alignment, Some(Alignment::Center));

    let unknown = paragraph(&doc, "未知样式");
    assert_eq!(unknown.style, StyleId::NORMAL);
    assert_eq!(unknown.props.alignment, Some(Alignment::Justify));
    assert_eq!(unknown.props.line_spacing, None);
    // A paragraph style used as a character style is ignored.
    assert_eq!(unknown.runs[0].props.style, None);

    let official = paragraph(&doc, "智能内容控件自定义");
    assert_eq!(official.style, StyleId::new("ab"));
    assert_eq!(official.props.space_before, Some(7.8));
    assert_eq!(paragraph(&doc, "引用").style, StyleId::QUOTE);

    let symbols = paragraph(&doc, "甲\t乙\n丙\n丁-戊\u{F0FC}");
    let symbol = symbols.runs.last().unwrap();
    assert_eq!(symbol.text, "\u{F0FC}");
    assert_eq!(symbol.props.font_family.as_deref(), Some("Wingdings"));
}

#[test]
fn hyperlinks_and_fields() {
    let doc = import().document;
    let links = paragraph(&doc, "链接：示例网站 和 目录断链");
    let site = &run(links, "示例网站").props;
    assert_eq!(
        site.link.as_deref(),
        Some("https://www.example.com/?a=1&b=2")
    );
    assert_eq!(site.style, Some(StyleId::HYPERLINK));
    assert_eq!(run(links, "目录").props.link.as_deref(), Some("#_Toc1"));
    assert_eq!(run(links, "断链").props.link, None);

    let fields = paragraph(&doc, "中国政府网，日期：2024年1月1日，页码\u{fffc}");
    let gov = &run(fields, "中国政府网").props;
    assert_eq!(gov.link.as_deref(), Some("https://www.gov.cn/"));
    assert_eq!(gov.style, Some(StyleId::HYPERLINK));
    assert!(
        fields
            .runs
            .iter()
            .skip(1)
            .all(|run| run.props.link.is_none())
    );
    assert!(!doc.plain_text().contains("HYPERLINK"));
    assert!(!doc.plain_text().contains("嵌套结果"));
    let accepted = doc.shown(View::Final).plain_text();
    assert!(accepted.contains("修订：新增\n"));
    assert!(!accepted.contains("删除") && !accepted.contains("移走"));
}

#[test]
fn lists_from_numbering_and_styles() {
    use kernova_document::{ListLevel, NumberFormat};

    let doc = import().document;
    let list_of = |text: &str| paragraph(&doc, text).list;
    let def = |text: &str| doc.list(list_of(text).unwrap().list).unwrap().clone();

    let bullet = list_of("项目一").unwrap();
    assert_eq!(bullet.level, 0);
    // Both levels explicitly set an empty marker. Retain that distinction
    // from a missing lvlText, which uses the default bullet.
    let blank = ListLevel {
        format: None,
        text: String::new(),
        start: 1,
    };
    let mut bullets = ListDef::bullet();
    bullets.levels = [(0, blank.clone()), (1, blank)].into();
    assert_eq!(def("项目一"), bullets);
    let nested = list_of("子项目").unwrap();
    assert_eq!((nested.list, nested.level), (bullet.list, 1));
    assert_eq!(
        paragraph(&doc, "项目一").props.first_line_indent,
        Some(-21.0)
    );

    // numId 2 and 5 share an abstract definition and so one sequence;
    // numId 3 restarts at 3.
    let chinese = |start, second: &str| ListDef {
        kind: ListKind::Ordered,
        start,
        levels: [
            (
                0,
                ListLevel {
                    format: Some(NumberFormat::ChineseCounting),
                    text: "%1、".into(),
                    start,
                },
            ),
            (
                1,
                ListLevel {
                    format: Some(NumberFormat::Decimal),
                    text: second.into(),
                    start: 1,
                },
            ),
        ]
        .into(),
    };
    assert_eq!(def("第一条"), chinese(1, "(%2)"));
    assert_eq!(list_of("第一条"), list_of("第二条"));
    assert_eq!(paragraph(&doc, "第一条").style, StyleId::new("a7"));
    assert_eq!(def("从三开始"), chinese(3, "(%2)"));
    assert_ne!(
        list_of("从三开始").unwrap().list,
        list_of("第一条").unwrap().list
    );
    assert_eq!(list_of("不是列表"), None);
    assert_eq!(list_of("未知列表"), None);

    // Headings numbered through their styles, with levels from w:pStyle.
    let h1 = list_of("总体要求").unwrap();
    assert_eq!(h1.level, 0);
    assert_eq!(def("总体要求"), chinese(1, "%1.%2"));
    let h2 = list_of("具体措施").unwrap();
    assert_eq!((h2.list, h2.level), (h1.list, 1));
    assert_eq!(list_of("不编号的标题"), None);

    // Lists are created in reading order, only for numbering in use.
    assert_eq!(doc.lists().len(), 4);
}

#[test]
fn sections_page_setup_and_metadata() {
    let imported = import();
    let doc = imported.document;
    let page = doc.page();
    assert_eq!(page.width, 595.3);
    assert_eq!(page.height, 841.9);
    assert_eq!(page.margins.top, 72.0);
    assert_eq!(page.margins.left, 90.0);
    assert_eq!(page.margins.right, 90.0);
    assert_eq!(page.margins.header, 42.55);
    assert_eq!(page.margins.footer, 49.6);
    // The first section is on its side, and the second starts on a new page.
    let spans = doc.section_spans();
    assert_eq!(spans.len(), 2);
    let first = doc.section(spans[0].id).unwrap();
    assert!(first.page.is_landscape() && !page.is_landscape());
    let end = paragraph(&doc, "第一节结束");
    assert_eq!(end.section, Some(spans[0].id));
    let second = doc.section(spans[1].id).unwrap();
    assert_eq!(second.start, kernova_document::SectionStart::NextPage);
    assert_eq!(paragraph(&doc, "具体措施").props.page_break_before, None);
    assert_eq!(paragraph(&doc, "\u{c}").runs[0].text, "\u{c}");

    let meta = doc.meta();
    assert_eq!(meta.title.as_deref(), Some("关于开展年度工作的通知"));
    assert_eq!(meta.author.as_deref(), Some("张三"));
    assert_eq!(meta.subject.as_deref(), Some("工作安排"));
    assert_eq!(meta.keywords.as_deref(), Some("通知;年度"));
    assert_eq!(meta.description.as_deref(), Some("测试文档"));
}

#[test]
fn imported_document_exports_again() {
    let mut doc = import().document;
    // On its own, not in the file it came from.
    doc.set_source(None);
    let bytes = kernova_docx::export(&doc).unwrap();
    let back = kernova_docx::import(&bytes).unwrap();
    assert!(back.warnings.is_empty(), "{:?}", back.warnings);
    assert_eq!(back.document.plain_text(), doc.plain_text());
    assert_eq!(back.document.styles(), doc.styles());
}

/// WPS writes localized style names and sometimes no default flag.
#[test]
fn wps_localized_style_names() {
    let styles = r#"
<w:style w:type="paragraph" w:styleId="1"><w:name w:val="正文"/><w:rPr><w:sz w:val="24"/></w:rPr></w:style>
<w:style w:type="paragraph" w:styleId="2"><w:name w:val="标题 1"/><w:basedOn w:val="1"/><w:next w:val="1"/>
  <w:rPr><w:b/><w:sz w:val="44"/></w:rPr></w:style>
<w:style w:type="paragraph" w:styleId="3"><w:name w:val="标题 3"/><w:basedOn w:val="1"/></w:style>
<w:style w:type="paragraph" w:styleId="4"><w:name w:val="标题"/><w:basedOn w:val="1"/></w:style>
<w:style w:type="paragraph" w:styleId="5"><w:name w:val="引用"/><w:basedOn w:val="1"/></w:style>
<w:style w:type="character" w:styleId="6"><w:name w:val="超链接"/><w:rPr><w:color w:val="0000FF"/></w:rPr></w:style>
<w:style w:type="paragraph" w:styleId="7"><w:name w:val="正文缩进"/><w:basedOn w:val="1"/>
  <w:pPr><w:ind w:firstLineChars="200"/></w:pPr></w:style>"#;
    let body = r#"
<w:p><w:pPr><w:pStyle w:val="2"/></w:pPr><w:r><w:t>一级</w:t></w:r></w:p>
<w:p><w:pPr><w:pStyle w:val="3"/></w:pPr><w:r><w:t>三级</w:t></w:r></w:p>
<w:p><w:pPr><w:pStyle w:val="4"/></w:pPr><w:r><w:t>题目</w:t></w:r></w:p>
<w:p><w:pPr><w:pStyle w:val="5"/></w:pPr><w:r><w:t>引文</w:t></w:r></w:p>
<w:p><w:pPr><w:pStyle w:val="7"/></w:pPr><w:r><w:rPr><w:rStyle w:val="6"/></w:rPr><w:t>缩进</w:t></w:r></w:p>
<w:p><w:r><w:t>正文</w:t></w:r></w:p>"#;
    let bytes = Docx {
        body,
        styles: Some(styles),
        numbering: None,
        extra_rels: "",
        core: None,
    }
    .build();
    let imported = kernova_docx::import(&bytes).unwrap();
    assert!(imported.warnings.is_empty(), "{:?}", imported.warnings);
    let doc = imported.document;
    assert_eq!(paragraph(&doc, "一级").style, StyleId::heading(1));
    assert_eq!(paragraph(&doc, "三级").style, StyleId::heading(3));
    assert_eq!(paragraph(&doc, "题目").style, StyleId::TITLE);
    assert_eq!(paragraph(&doc, "引文").style, StyleId::QUOTE);
    assert_eq!(doc.heading_level(paragraph(&doc, "三级")), Some(3));
    let indented = paragraph(&doc, "缩进");
    assert_eq!(indented.runs[0].props.style, Some(StyleId::HYPERLINK));
    // 2 characters of the 12 point body text.
    let style = doc.styles().get(&indented.style).unwrap();
    assert_eq!(style.paragraph.first_line_indent, Some(24.0));
    let normal = doc.styles().get(&StyleId::NORMAL).unwrap();
    assert_eq!(normal.name, "Normal");
    assert_eq!(normal.run.font_size, Some(12.0));
    let h1 = doc.styles().get(&StyleId::heading(1)).unwrap();
    assert_eq!(h1.based_on, Some(StyleId::NORMAL));
    assert_eq!(h1.next, Some(StyleId::NORMAL));
    assert_eq!(doc.page(), &kernova_document::PageSetup::a4());
}

/// Strict OOXML uses other namespace URIs and allows units on lengths.
#[test]
fn strict_namespaces_and_universal_measures() {
    let document = r#"<?xml version="1.0" encoding="UTF-8"?>
<x:document xmlns:x="http://purl.oclc.org/ooxml/wordprocessingml/main" xmlns:rr="http://purl.oclc.org/ooxml/officeDocument/relationships">
<x:body><x:p><x:pPr><x:jc x:val="end"/><x:ind x:start="1in"/></x:pPr><x:hyperlink rr:id="L"><x:r><x:rPr><x:b x:val="true"/><x:sz x:val="12pt"/></x:rPr><x:t>strict</x:t></x:r></x:hyperlink></x:p>
<x:sectPr><x:pgSz x:w="8.5in" x:h="11in"/></x:sectPr></x:body></x:document>"#;
    let root_rels = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="a" Type="http://purl.oclc.org/ooxml/officeDocument/relationships/officeDocument" Target="/doc/main.xml"/></Relationships>"#;
    let rels = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="L" Type="http://purl.oclc.org/ooxml/officeDocument/relationships/hyperlink" Target="https://strict.example" TargetMode="External"/></Relationships>"#;
    let bytes = common::package(&[
        ("_rels/.rels", root_rels),
        ("doc/main.xml", document),
        ("doc/_rels/main.xml.rels", rels),
    ]);
    let doc = kernova_docx::import(&bytes).unwrap().document;
    let p = paragraph(&doc, "strict");
    assert_eq!(p.props.alignment, Some(Alignment::Right));
    assert_eq!(p.props.indent_left, Some(72.0));
    let props = &p.runs[0].props;
    assert_eq!(props.bold, Some(true));
    assert_eq!(props.font_size, Some(12.0));
    assert_eq!(props.link.as_deref(), Some("https://strict.example"));
    assert_eq!(doc.page().width, 612.0);
    assert_eq!(doc.page().height, 792.0);
}
