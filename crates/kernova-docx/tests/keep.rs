//! Saving into the file a document came from: what Kernova does not show
//! stays, follows the text it is about, and goes when that goes.
//!
//! `fixtures/rich.txt` is a document written by hand that has a bit of
//! everything. Each test changes it in one way and looks at the parts.

mod common;

use common::unzip;
use kernova_document::{
    BlockId, Color, Comment, Document, Field, FieldKind, ImageData, InlineImage, ListDef, ListRef,
    Moment, Origin, PageEdge, PageKind, Paragraph, Position, Range, RunProps, SectionId, Stamp,
    Style, StyleId, StyleListing, ThemeColor, ThemeFonts, ThemeSlot, Tx,
};
use kernova_docx::{Exported, FileKind, export, export_as, export_source, has_macros, import};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{Cursor, Write};
use zip::write::SimpleFileOptions;

const BODY: &str = "word/document.xml";

/// The parts of the fixture, in its order.
fn sections() -> Vec<(String, Vec<u8>)> {
    let text = include_str!("fixtures/rich.txt").replace("\r\n", "\n");
    let is_hex = |name: &str| {
        [".png", ".xlsx", ".bin"]
            .iter()
            .any(|end| name.ends_with(end))
    };
    let parts = format!("\n{text}");
    let parts = parts.split("\n### ").skip(1).map(|section| {
        let (name, body) = section.split_once('\n').unwrap();
        let body = body.trim_end_matches('\n');
        let bytes = if is_hex(name) {
            (0..body.len())
                .step_by(2)
                .map(|i| u8::from_str_radix(&body[i..i + 2], 16).unwrap())
                .collect()
        } else {
            body.as_bytes().to_vec()
        };
        (name.to_owned(), bytes)
    });
    parts.collect()
}

fn pack(parts: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, bytes) in parts {
        zip.start_file(name, SimpleFileOptions::default()).unwrap();
        zip.write_all(bytes).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

fn rich() -> Vec<u8> {
    pack(&sections())
}

/// The fixture with some text of a part replaced, or with more parts.
fn rich_with(changes: &[(&str, &str, &str)], more: &[(&str, &str)]) -> Vec<u8> {
    let mut parts = sections();
    for (part, from, to) in changes {
        let (_, bytes) = parts.iter_mut().find(|(name, _)| name == part).unwrap();
        let text = String::from_utf8(std::mem::take(bytes)).unwrap();
        assert!(text.contains(from), "{part} has no {from}");
        *bytes = text.replace(from, to).into_bytes();
    }
    let more = more.iter();
    parts.extend(more.map(|(name, text)| ((*name).to_owned(), text.as_bytes().to_vec())));
    pack(&parts)
}

type Parts = BTreeMap<String, String>;

fn unpack(bytes: &[u8]) -> Parts {
    unzip(bytes).into_iter().collect()
}

/// A file being changed.
struct Changed {
    before: Parts,
    doc: Document,
}

impl Changed {
    fn new() -> Changed {
        Changed::from(rich())
    }

    fn from(bytes: Vec<u8>) -> Changed {
        Changed {
            before: unpack(&bytes),
            doc: import(&bytes).unwrap().document,
        }
    }

    fn edit<T>(
        &mut self,
        f: impl FnOnce(&mut Tx<'_>) -> Result<T, kernova_document::EditError>,
    ) -> T {
        self.doc.edit(Origin::User, f).unwrap().0
    }

    /// The first paragraph that has this text in it.
    fn find(&self, text: &str) -> BlockId {
        let mut all = self.doc.all_paragraphs();
        let found = all.find(|(_, paragraph)| paragraph.text().contains(text));
        found.unwrap_or_else(|| panic!("no {text}")).0
    }

    /// The place before some text.
    fn before(&self, text: &str) -> Position {
        let id = self.find(text);
        let offset = self.doc.paragraph(id).unwrap().text().find(text).unwrap();
        Position::new(id, offset)
    }

    fn after(&self, text: &str) -> Position {
        let start = self.before(text);
        Position::new(start.block, start.offset + text.len())
    }

    fn range(&self, text: &str) -> Range {
        Range::new(self.before(text), self.after(text))
    }

    fn save(&self) -> Parts {
        let file = export_as(&self.doc, FileKind::Document).unwrap();
        assert_eq!(file.look_lost, None);
        unpack(&file.bytes)
    }

    /// The parts that are not as they were, came or went.
    fn changed(&self, now: &Parts) -> BTreeSet<String> {
        let names = self.before.keys().chain(now.keys());
        let is_other = |name: &&String| self.before.get(*name) != now.get(*name);
        names.filter(is_other).cloned().collect()
    }
}

fn set(names: &[&str]) -> BTreeSet<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

/// The markup from one text to the next after it, both included.
fn cut<'t>(markup: &'t str, from: &str, to: &str) -> &'t str {
    let start = markup
        .find(from)
        .unwrap_or_else(|| panic!("no {from} in {markup}"));
    let rest = &markup[start..];
    let end = rest.find(to).unwrap_or_else(|| panic!("no {to} in {rest}"));
    &rest[..end + to.len()]
}

/// The paragraph that has some text in it, as markup.
fn paragraph<'t>(markup: &'t str, text: &str) -> &'t str {
    let at = markup
        .find(text)
        .unwrap_or_else(|| panic!("no {text} in {markup}"));
    let start = markup[..at]
        .rfind("<w:p ")
        .max(markup[..at].rfind("<w:p>"))
        .unwrap();
    let end = markup[at..].find("</w:p>").unwrap();
    &markup[start..at + end + "</w:p>".len()]
}

fn count(markup: &str, text: &str) -> usize {
    markup.matches(text).count()
}

fn plain(text: &str) -> Paragraph {
    Paragraph::with_text(text)
}

fn comment(name: &str) -> Comment {
    Comment::new(Stamp {
        author: name.into(),
        at: Some(Moment::new(1_767_225_600, 480)),
    })
}

fn png() -> ImageData {
    let parts = sections();
    let (_, bytes) = parts
        .iter()
        .find(|(name, _)| name.ends_with(".png"))
        .unwrap();
    // Another picture than the file's: one with more at its end.
    let mut bytes = bytes.clone();
    bytes.push(0);
    ImageData::from_bytes(bytes).unwrap()
}

#[test]
fn an_untouched_file_is_the_same_file() {
    let bytes = rich();
    let doc = import(&bytes).unwrap().document;
    assert!(export(&doc).unwrap() == bytes);
    let (exported, _) = export_source(&doc).unwrap().unwrap();
    assert!(exported.bytes == bytes && !exported.signature_removed);

    // A change that is taken back leaves nothing behind.
    let mut history = kernova_document::History::default();
    let mut changed = doc.clone();
    let id = changed.paragraphs().nth(3).unwrap().0;
    let (_, done) = changed
        .edit(Origin::User, |tx| {
            tx.insert_text(Position::new(id, 0), "多了")?;
            let chart = tx.doc().paragraphs().nth(7).unwrap().0;
            tx.remove_block(chart)?;
            tx.update_section(SectionId::LAST, |section| section.page.margins.left = 20.0)
        })
        .unwrap();
    history.record(done);
    assert!(export(&changed).unwrap() != bytes);
    history.undo(&mut changed).unwrap();
    assert!(export(&changed).unwrap() == bytes);
}

#[test]
fn what_the_file_holds_is_told() {
    let imported = import(&rich()).unwrap();
    assert!(
        imported
            .document
            .images()
            .values()
            .any(|data| data.effects().trim == [0.1, 0., 0.1, 0.])
    );
    assert_eq!(
        imported.kept,
        [
            "脚注 1 条",
            "尾注 1 条",
            "图表 1 个",
            "文本框 1 个",
            "嵌入的对象 1 个",
            "公式 1 个",
        ]
    );
    assert_eq!(
        imported.warnings,
        ["不等宽分栏、分隔线、复杂页面边框、行号或整节竖排可能会简化显示。",]
    );
}

#[test]
fn typing_changes_the_text_and_nothing_else() {
    let mut file = Changed::new();
    let at = file.after("普通的");
    file.edit(|tx| tx.insert_text(at, "三个"));
    let now = file.save();
    assert_eq!(file.changed(&now), set(&[BODY]));
    let expected = file.before[BODY].replace("普通的字，", "普通的三个字，");
    assert_eq!(now[BODY], expected);

    // In a cell, in a list, in a header: the same.
    for (part, text) in [
        (BODY, "材料"),
        (BODY, "第二条"),
        ("word/header2.xml", "第二节的页眉"),
        ("word/comments.xml", "核对过了"),
    ] {
        let mut file = Changed::new();
        let at = file.after(text);
        file.edit(|tx| tx.insert_text(at, "？"));
        let now = file.save();
        assert_eq!(file.changed(&now), set(&[part]), "{text}");
        let expected = file.before[part].replacen(text, &format!("{text}？"), 1);
        assert_eq!(now[part], expected);
    }
}

#[test]
fn letters_keep_what_their_run_says() {
    let mut file = Changed::new();
    let (inside, other) = (file.after("发光"), file.range("主题"));
    file.edit(|tx| {
        tx.format_text(other, |props| props.italic = Some(true))?;
        tx.insert_text(inside, "又长")
    });
    let now = file.save();
    let own = paragraph(&now[BODY], "普通的字");
    assert!(own.contains("发光又长的字</w:t>"));
    assert_eq!(count(own, "<w14:glow"), 1);
    // The run that was cut in two says the same twice, but for the new.
    assert_eq!(
        count(own, r#"<w:color w:val="4472C4" w:themeColor="accent1"/>"#),
        3
    );
    let changed = cut(own, "<w:i/>", "</w:r>");
    assert!(changed.contains(r#"w:themeColor="accent1"/>"#) && changed.contains("主题</w:t>"));
    // What it says of its spacing in lines and characters is as it was.
    assert!(own.contains(r#"<w:spacing w:beforeLines="50" w:before="156"/>"#));
    assert!(own.contains(r#"w:firstLineChars="200""#));
    assert!(own.contains("w:footnoteReference") && own.contains("w:endnoteReference"));
}

#[test]
fn another_colour_is_no_longer_the_themes() {
    let mut file = Changed::new();
    let range = file.range("，主题色");
    file.edit(|tx| {
        tx.format_text(range, |props| {
            props.color = Some(Color::rgb(1, 2, 3));
        })
    });
    let now = file.save();
    let own = paragraph(&now[BODY], "普通的字");
    assert!(own.contains(r#"<w:color w:val="010203"/>"#), "{own}");
}

const THEME: &str = "word/theme/theme1.xml";

#[test]
fn another_theme_changes_its_part_and_all_that_follows_it() {
    let mut file = Changed::new();
    let colour = |doc: &Document| {
        let at = doc
            .paragraphs()
            .flat_map(|(_, paragraph)| &paragraph.runs)
            .find(|run| run.text.contains("主题色"));
        at.unwrap().props.color.unwrap()
    };
    assert_eq!(colour(&file.doc), Color::theme(ThemeSlot::Accent1));
    file.edit(|tx| {
        let mut theme = tx.doc().theme().clone();
        theme.name = "夏天".into();
        theme.colors.accents[0] = Color::rgb(0x11, 0x22, 0x33);
        theme.fonts.body.latin = "Georgia".into();
        theme.fonts.body.east_asian = "楷体".into();
        tx.set_theme(theme)
    });
    let now = file.save();
    assert_eq!(file.changed(&now), set(&[THEME]));
    let (own, old) = (&now[THEME], &file.before[THEME]);
    assert!(own.contains(r#"<a:accent1><a:srgbClr val="112233"/></a:accent1>"#));
    // What did not change is as it was.
    for (from, to) in [
        ("<a:dk1>", "</a:lt2>"),
        ("<a:accent2>", "</a:folHlink>"),
        ("<a:majorFont>", "</a:majorFont>"),
        ("<a:fmtScheme", "</a:fmtScheme>"),
    ] {
        assert_eq!(cut(own, from, to), cut(old, from, to));
    }
    let body = cut(own, "<a:minorFont>", "</a:minorFont>");
    assert!(body.contains(r#"<a:latin typeface="Georgia"/><a:ea typeface="楷体"/>"#));
    assert!(body.contains(r#"<a:font script="Hans" typeface="楷体"/>"#));
    let back = import(&export(&file.doc).unwrap()).unwrap().document;
    assert_eq!(back.theme(), file.doc.theme());
    assert_eq!(colour(&back).to_hex(), "112233");
}

#[test]
fn colours_and_fonts_of_the_theme_go_on_text() {
    let mut file = Changed::new();
    let range = file.range("普通的字");
    file.edit(|tx| {
        tx.format_text(range, |props| {
            props.color = Some(Color::theme(ThemeColor::darker(ThemeSlot::Accent2, 0.25)));
            props.highlight = Some(Color::theme(ThemeColor::lighter(ThemeSlot::Accent6, 0.8)));
            props.font_family = Some(ThemeFonts::HEADING_LATIN.into());
            props.font_family_east_asia = Some(ThemeFonts::HEADING_EAST_ASIAN.into());
        })
    });
    let now = file.save();
    assert_eq!(file.changed(&now), set(&[BODY]));
    let own = paragraph(&now[BODY], "普通的字");
    for markup in [
        r#"<w:rFonts w:asciiTheme="majorHAnsi" w:hAnsiTheme="majorHAnsi" w:eastAsiaTheme="majorEastAsia"/>"#,
        r#"<w:color w:val="C55A11" w:themeColor="accent2" w:themeShade="BF"/>"#,
        r#"<w:shd w:val="clear" w:color="auto" w:fill="E2F0D9" w:themeFill="accent6" w:themeFillTint="33"/>"#,
    ] {
        assert!(own.contains(markup), "{markup}\n{own}");
    }

    // Another tint of the same colour, and then a colour of its own.
    let range = file.range("，主题色");
    file.edit(|tx| {
        tx.format_text(range, |props| {
            props.color = Some(Color::theme(ThemeColor::lighter(ThemeSlot::Accent1, 0.4)));
        })
    });
    let now = file.save();
    let own = paragraph(&now[BODY], "普通的字");
    let lighter = r#"<w:color w:val="8FAADC" w:themeColor="accent1" w:themeTint="99"/>"#;
    assert!(own.contains(lighter), "{own}");
}

/// A file that has no theme, as other programs write them, is given one with
/// the first thing that follows it.
#[test]
fn a_file_without_a_theme_gets_one_when_it_needs_it() {
    let mut builder = Document::builder();
    builder.push(plain("一二三"));
    let mut file = Changed::from(export(&builder.build()).unwrap());
    assert!(!file.before.contains_key(THEME));
    let range = file.range("二");
    file.edit(|tx| tx.format_text(range, |props| props.bold = Some(true)));
    assert!(!file.save().contains_key(THEME));
    file.edit(|tx| {
        tx.format_text(range, |props| {
            props.color = Some(Color::theme(ThemeSlot::Accent3));
        })
    });
    let now = file.save();
    assert!(now[THEME].contains(r#"<a:accent3><a:srgbClr val="A5A5A5"/></a:accent3>"#));
    assert!(now["[Content_Types].xml"].contains(r#"PartName="/word/theme/theme1.xml""#));
    assert!(now["word/_rels/document.xml.rels"].contains("theme/theme1.xml"));
    let back = import(&export(&file.doc).unwrap()).unwrap().document;
    assert_eq!(back.plain_text(), "一二三");
    assert_eq!(back.format_version(), 2);
}

#[test]
fn tables_of_contents_and_bookmarks_follow_the_text() {
    let mut file = Changed::new();
    // The heading is typed into, and moved to the end.
    let (at, heading, last) = (
        file.after("第一章"),
        file.find("第一章 总则"),
        file.find("对象，见"),
    );
    file.edit(|tx| {
        tx.insert_text(at, "新")?;
        tx.move_blocks(heading, heading, Some(last))
    });
    let now = file.save();
    assert_eq!(file.changed(&now), set(&[BODY]));
    let own = paragraph(&now[BODY], "第一章新 总则");
    assert!(own.contains(r#"<w:bookmarkStart w:id="0" w:name="_Toc100"/>"#));
    assert!(own.contains(r#"<w:bookmarkEnd w:id="0"/>"#));
    let contents = cut(&now[BODY], "<w:sdt>", "</w:sdt>");
    assert_eq!(contents, cut(&file.before[BODY], "<w:sdt>", "</w:sdt>"));

    // With the heading goes its bookmark, and with the last line of the
    // contents the field.
    let mut file = Changed::new();
    let (heading, line) = (file.find("第一章 总则"), file.find("\t1"));
    let next = file.doc.paragraphs().nth(2).unwrap().0;
    file.edit(|tx| {
        tx.remove_block(heading)?;
        tx.remove_block(line)?;
        tx.remove_block(next)
    });
    let now = file.save();
    assert!(!now[BODY].contains("bookmark"));
    assert!(!now[BODY].contains("fldChar") && !now[BODY].contains("Table of Contents"));
}

#[test]
fn tracked_changes_stay() {
    let mut file = Changed::new();
    let (at, bold) = (file.after("原"), file.range("上的"));
    file.edit(|tx| {
        tx.format_text(bold, |props| props.bold = Some(true))?;
        tx.insert_text(at, "文")
    });
    let now = file.save();
    let own = paragraph(&now[BODY], "原文来");
    assert!(own.contains("<w:delText>删掉的</w:delText>"));
    assert!(own.contains("<w:rPrChange"));
    // What was put in is cut in three runs, all in the one change.
    let put = cut(own, "<w:ins ", "</w:ins>");
    assert_eq!(count(put, "<w:r "), 3);
    assert_eq!(count(own, "<w:ins "), 1);

    // A link goes around the change, not into it, and each piece of that
    // has a number of its own.
    let mut file = Changed::new();
    let link = file.range("上的");
    file.edit(|tx| {
        tx.format_text(link, |props| {
            props.link = Some("https://example.org/".into())
        })
    });
    let now = file.save();
    let own = paragraph(&now[BODY], "原来");
    let link = cut(own, "<w:hyperlink ", "</w:hyperlink>");
    assert!(link.contains("<w:ins "), "{link}");
    let ids: Vec<&str> = own
        .match_indices("<w:ins ")
        .map(|(at, _)| cut(&own[at..], "w:id=", " "))
        .collect();
    assert_eq!(ids.len(), 3);
    assert_eq!(ids.iter().collect::<BTreeSet<_>>().len(), 3, "{ids:?}");
}

#[test]
fn comments_that_are_not_touched_stay_as_they_are() {
    let mut file = Changed::new();
    let at = file.after("这一句没有");
    file.edit(|tx| tx.insert_text(at, "。"));
    let now = file.save();
    assert_eq!(file.changed(&now), set(&[BODY]));

    // One more in the thread, and the thread resolved.
    let mut file = Changed::new();
    let first = file.doc.comment_threads()[0].id;
    file.edit(|tx| {
        tx.reply_to_comment(first, comment("王芳"), vec![plain("多谢")])?;
        tx.update_comment(first, |comment| comment.done = true)
    });
    let now = file.save();
    assert_eq!(
        file.changed(&now),
        set(&[
            BODY,
            "word/comments.xml",
            "word/commentsExtended.xml",
            "word/commentsIds.xml",
            "word/people.xml",
        ])
    );
    let own = &now["word/comments.xml"];
    let old = &file.before["word/comments.xml"];
    for id in ["0", "1"] {
        let from = format!(r#"<w:comment w:id="{id}""#);
        assert_eq!(
            cut(own, &from, "</w:comment>"),
            cut(old, &from, "</w:comment>")
        );
    }
    assert_eq!(count(own, "<w:comment "), 3);
    let extended = &now["word/commentsExtended.xml"];
    assert_eq!(count(extended, r#"w15:paraIdParent="0E000001""#), 2);
    assert!(extended.contains(r#"<w15:commentEx w15:paraId="0E000001" w15:done="1"/>"#));
    assert!(now["word/people.xml"].contains("S::lilei@example.com::1"));
    // Its marks are around the text the thread is on.
    let own = paragraph(&now[BODY], "这一句");
    let on = cut(own, "<w:commentRangeStart", "<w:commentRangeEnd");
    assert_eq!(count(on, "<w:commentRangeStart"), 3);
    assert!(on.contains("有批注"));
    assert_eq!(count(own, "<w:commentReference"), 3);
}

#[test]
fn comments_come_and_go() {
    let mut file = Changed::new();
    let first = file.doc.comment_threads()[0].id;
    file.edit(|tx| tx.remove_comment(first));
    let now = file.save();
    assert!(!now[BODY].contains("comment"));
    for part in ["comments", "commentsExtended", "commentsIds"] {
        let part = now.get(&format!("word/{part}.xml"));
        assert!(part.is_none_or(|part| !part.contains("0E00000")));
    }

    let mut file = Changed::new();
    let on = Range::new(file.before("第一条"), file.after("第二条"));
    file.edit(|tx| tx.add_comment(on, comment("王芳"), vec![plain("两条都"), plain("看看")]));
    let now = file.save();
    let own = &now["word/comments.xml"];
    assert_eq!(count(own, "<w:comment "), 3);
    let new = cut(own, r#"<w:comment w:id="2""#, "</w:comment>");
    assert!(new.contains("两条都") && new.contains("看看") && new.contains("<w:annotationRef/>"));
    // The styles of the comments are the file's.
    assert!(!file.changed(&now).contains("word/styles.xml"));
    assert!(paragraph(&now[BODY], "第一条</w:t>").contains(r#"<w:commentRangeStart w:id="2"/>"#));
    let end = paragraph(&now[BODY], "第二条</w:t>");
    assert!(end.contains(r#"<w:commentRangeEnd w:id="2"/>"#));
    assert!(end.contains(r#"<w:rStyle w:val="a8"/></w:rPr><w:commentReference w:id="2"/>"#));
}

/// The part of the comments has only the prefixes that it needed so far.
#[test]
fn a_new_comment_can_hold_a_picture() {
    let picture = r#" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main""#;
    let mut file = Changed::new();
    assert!(!file.before["word/comments.xml"].contains(picture));
    let on = Range::new(file.before("第一条"), file.after("第一条"));
    file.edit(|tx| {
        let image = tx.add_image(png())?;
        let id = tx.add_comment(on, comment("王芳"), vec![plain("见图")])?;
        let at = Position::new(tx.doc().story(id).unwrap()[0].id, 0);
        tx.insert_image(
            at,
            InlineImage {
                placement: None,
                image,
                width: 10.0,
                height: 5.0,
            },
        )
    });
    let now = file.save();
    let own = &now["word/comments.xml"];
    assert!(own.contains("<a:blip ") && own.contains(picture));
    assert!(now.contains_key("word/_rels/comments.xml.rels"));
}

#[test]
fn notes_go_with_their_marks_and_are_copied_with_them() {
    let mut file = Changed::new();
    let mark = file.after("主题色");
    let mark = Range::new(mark, Position::new(mark.block, mark.offset + 3));
    file.edit(|tx| tx.delete(mark));
    let now = file.save();
    assert_eq!(
        file.changed(&now),
        set(&[BODY, "word/footnotes.xml", "word/_rels/footnotes.xml.rels"])
    );
    let notes = &now["word/footnotes.xml"];
    assert!(!notes.contains("脚注里的话") && count(notes, "<w:footnote ") == 2);

    // Two marks need two notes.
    let mut file = Changed::new();
    let (id, at) = (file.find("普通的字"), file.after("第一节到此为止"));
    let copy = file.doc.paragraph(id).unwrap().clone();
    file.edit(|tx| tx.insert_paragraphs(Some(at.block), vec![copy]));
    let now = file.save();
    let notes = &now["word/footnotes.xml"];
    assert_eq!(count(notes, "脚注里的话"), 2);
    assert_eq!(count(notes, r#"<w:hyperlink r:id="rId1""#), 2);
    assert_eq!(count(&now["word/endnotes.xml"], "尾注里的话"), 2);
    let marks: BTreeSet<&str> = (now[BODY].match_indices("<w:footnoteReference "))
        .map(|(at, _)| cut(&now[BODY][at..], "<", ">"))
        .collect();
    assert_eq!(marks.len(), 2);
}

#[test]
fn formulas_are_whole_or_gone() {
    let mut file = Changed::new();
    let (at, bold) = (file.after(" 在"), file.range("公式"));
    file.edit(|tx| {
        tx.insert_text(at, "正")?;
        tx.format_text(bold, |props| props.bold = Some(true))
    });
    let now = file.save();
    let own = paragraph(&now[BODY], "公式");
    assert_eq!(
        cut(own, "<m:oMath>", "</m:oMath>"),
        cut(&file.before[BODY], "<m:oMath>", "</m:oMath>")
    );
    let mut file = Changed::new();
    let range = file.range("x2");
    file.edit(|tx| tx.delete(range));
    assert!(!file.save()[BODY].contains("<m:"));
}

#[test]
fn objects_are_moved_copied_and_taken_out_with_their_parts() {
    // The chart, moved into the table.
    let mut file = Changed::new();
    let chart = file.doc.paragraphs().nth(7).unwrap().0;
    let to = file.after("材料");
    file.edit(|tx| {
        let copy = tx.doc().paragraph(chart).unwrap().clone();
        tx.remove_block(chart)?;
        tx.insert_fragment(to, vec![copy])
    });
    let now = file.save();
    assert_eq!(file.changed(&now), set(&[BODY]));
    let table = cut(&now[BODY], "<w:tbl>", "</w:tbl>");
    assert!(table.contains(r#"r:id="rId20""#));

    // A copy of it is a chart of its own, with a table of its own.
    let mut file = Changed::new();
    let copy = file.doc.paragraph(chart).unwrap().clone();
    file.edit(|tx| tx.insert_paragraphs(Some(chart), vec![copy]));
    let now = file.save();
    let charts = |parts: &Parts| {
        let names = parts.keys().filter(|name| {
            name.starts_with("word/charts/chart") || name.starts_with("word/embeddings/book")
        });
        names.count()
    };
    assert_eq!((charts(&file.before), charts(&now)), (2, 4));
    let ids: BTreeSet<&str> = (now[BODY].match_indices("<wp:docPr "))
        .map(|(at, _)| cut(&now[BODY][at..], "id=", " "))
        .collect();
    assert_eq!(ids.len(), count(&now[BODY], "<wp:docPr "));

    // Without it the file has neither.
    let mut file = Changed::new();
    file.edit(|tx| tx.remove_block(chart));
    let now = file.save();
    assert_eq!(charts(&now), 0);
    assert!(!now["word/_rels/document.xml.rels"].contains("rId20"));
    assert!(!now["[Content_Types].xml"].contains("chart1"));

    // Embedded objects are shown by a shape that has a name.
    let mut file = Changed::new();
    let object = file.find("对象，见");
    let copy = file.doc.paragraph(object).unwrap().clone();
    file.edit(|tx| tx.insert_paragraphs(Some(object), vec![copy]));
    let now = file.save();
    let shapes: Vec<&str> = (now[BODY].match_indices("ShapeID="))
        .map(|(at, _)| cut(&now[BODY][at + 8..], "\"", " "))
        .collect();
    assert!(shapes.len() == 2 && shapes[0] != shapes[1], "{shapes:?}");
    for shape in shapes {
        assert_eq!(count(&now[BODY], &format!("<v:shape id={shape}")), 1);
    }
}

#[test]
fn a_text_box_keeps_both_ways_it_is_drawn() {
    let mut file = Changed::new();
    let (id, at) = (file.find("旁边有文本框"), file.after("旁边有"));
    file.edit(|tx| {
        tx.insert_text(at, "一个")?;
        tx.split_block(Position::new(id, 0)).map(|_| ())
    });
    let now = file.save();
    let own =
        |markup: &str| cut(markup, "<mc:AlternateContent>", "</mc:AlternateContent>").to_owned();
    assert_eq!(own(&now[BODY]), own(&file.before[BODY]));
    assert_eq!(count(&now[BODY], "框里的字"), 2);
}

#[test]
fn floating_an_existing_picture_keeps_the_graphic_and_uses_word_positions() {
    use kernova_document::{PicturePlacement, PictureWrap};
    let mut file = Changed::new();
    let at = file.before("图片");
    let picture = Range::new(Position::new(at.block, 0), at);
    let pos = PicturePlacement::on_page(72., 36., PictureWrap::Square);
    file.edit(|tx| {
        tx.format_text(picture, |props| {
            props.image.as_mut().unwrap().placement = Some(pos);
        })
    });
    let now = file.save();
    assert_eq!(file.changed(&now), set(&[BODY]));
    let own = paragraph(&now[BODY], "图片</w:t>");
    for fragment in [
        "<wp:anchor ",
        "<wp:wrapSquare",
        "<wp:posOffset>914400</wp:posOffset>",
        "<wp:posOffset>457200</wp:posOffset>",
        r#"<a:srcRect l="10000" r="10000"/>"#,
        r#"descr="说明 2""#,
    ] {
        assert!(own.contains(fragment), "{own}");
    }
    assert!(!own.contains("wp:inline"));
}

#[test]
fn a_hand_edited_wrap_outline_survives_resizing_moving_and_switching_modes() {
    use kernova_document::{PicturePlacement, PictureWrap, WrapPolygon, WrapSide};
    let mut file = Changed::new();
    let at = file.before("图片");
    let range = Range::new(Position::new(at.block, 0), at);
    let mut pos = PicturePlacement::on_page(72., 32., PictureWrap::Tight);
    pos.side = WrapSide::Largest;
    let poly =
        WrapPolygon::try_from(vec![(0, 0), (11777, 243), (21600, 21600), (0, 21600)]).unwrap();
    file.edit(|tx| {
        tx.format_text(range, |p| {
            p.image.as_mut().unwrap().placement = Some(pos);
            p.wrap_polygon = Some(poly.clone().into());
        })
    });
    let mut file = Changed::from(export_as(&file.doc, FileKind::Document).unwrap().bytes);
    let at = file.before("图片");
    let range = Range::new(Position::new(at.block, 0), at);
    file.edit(|tx| {
        tx.format_text(range, |p| {
            assert_eq!(p.wrap_polygon.as_deref(), Some(&poly));
            let picture = p.image.as_mut().unwrap();
            picture.width *= 1.5;
            let placement = picture.placement.as_mut().unwrap();
            assert_eq!(placement.side, WrapSide::Largest);
            placement.horizontal.1 = kernova_document::PictureOffset::Points(90.);
            placement.wrap = PictureWrap::Through;
        })
    });
    let parts = file.save();
    let drawing = paragraph(&parts[BODY], "图片</w:t>");
    for text in [
        "wp:wrapThrough",
        r#"wrapText="largest""#,
        r#"edited="1""#,
        r#"x="11777""#,
        r#"y="243""#,
        r#"descr="说明 2""#,
    ] {
        assert!(drawing.contains(text), "{drawing}");
    }
}

#[test]
fn changing_a_pictures_layer_and_wrap_rewrites_just_the_word_frame() {
    use kernova_document::{PicturePlacement, PictureWrap};
    let mut file = Changed::new();
    let at = file.before("图片");
    let range = Range::new(Position::new(at.block, 0), at);
    let mut pos = PicturePlacement::on_page(48., 72., PictureWrap::Tight);
    pos.distances = [6., 3., 12., 9.];
    file.edit(|tx| tx.format_text(range, |p| p.image.as_mut().unwrap().placement = Some(pos)));
    let bytes = export_as(&file.doc, FileKind::Document).unwrap().bytes;
    let mut file = Changed::from(bytes);
    assert!(file.before[BODY].contains("wp:wrapTight"));
    let at = file.before("图片");
    let range = Range::new(Position::new(at.block, 0), at);
    pos.layer += 17;
    pos.wrap = PictureWrap::Through;
    file.edit(|tx| tx.format_text(range, |p| p.image.as_mut().unwrap().placement = Some(pos)));
    let parts = file.save();
    let drawing = paragraph(&parts[BODY], "图片</w:t>");
    assert!(!drawing.contains("wp:wrapTight"));
    for key in [
        r#"relativeHeight="251658257""#,
        r#"distR="152400""#,
        "<wp:wrapThrough",
        "<wp:wrapPolygon",
        "<wp:start ",
        "<wp:lineTo ",
        r#"descr="说明 2""#,
        r#"<a:srcRect l="10000" r="10000"/>"#,
    ] {
        assert!(drawing.contains(key), "{drawing}");
    }
    assert_eq!(file.changed(&parts), set(&[BODY]));
}

#[test]
fn pictures_keep_how_they_are_drawn() {
    let mut file = Changed::new();
    let at = file.before("图片");
    let picture = Range::new(Position::new(at.block, 0), at);
    file.edit(|tx| {
        tx.format_text(picture, |props| {
            if let Some(image) = &mut props.image {
                (image.width, image.height) = (144.0, 72.0);
            }
        })
    });
    let now = file.save();
    assert_eq!(file.changed(&now), set(&[BODY]));
    let own = paragraph(&now[BODY], "图片</w:t>");
    let size = r#"cx="1828800" cy="914400""#;
    assert_eq!(count(own, size), 2, "{own}");
    assert!(own.contains(r#"<a:srcRect l="10000" r="10000"/>"#));
    assert!(own.contains(r#"prst="roundRect""#) && own.contains(r#"descr="说明 2""#));

    // A new one has a part, and the old one keeps its own.
    let mut file = Changed::new();
    file.edit(|tx| {
        let image = tx.add_image(png())?;
        let image = InlineImage {
            placement: None,
            image,
            width: 10.0,
            height: 5.0,
        };
        tx.insert_image(at, image)?;
        // The same again needs no second.
        tx.insert_image(at, image)
    });
    let now = file.save();
    assert_eq!(
        file.changed(&now),
        set(&[
            BODY,
            "word/_rels/document.xml.rels",
            "word/media/image2.png"
        ])
    );
}

#[test]
fn tables_keep_how_rows_and_cells_are() {
    let mut file = Changed::new();
    let table = *file.doc.tables().keys().next().unwrap();
    file.edit(|tx| {
        tx.insert_rows(table, 2, 1)?;
        Ok(())
    });
    let now = file.save();
    assert_eq!(file.changed(&now), set(&[BODY]));
    let rows = |markup: &str| -> Vec<String> {
        let table = cut(markup, "<w:tbl>", "</w:tbl>");
        let rows = table.split("<w:tr ").skip(1);
        rows.map(str::to_owned).collect()
    };
    let (old, new) = (rows(&file.before[BODY]), rows(&now[BODY]));
    assert_eq!((old.len(), new.len()), (3, 4));
    assert_eq!((&new[0], &new[1], &new[3]), (&old[0], &old[1], &old[2]));
    // The new one is like the one above it: as high, and with its first
    // cell in the merged one.
    assert!(new[2].contains(r#"<w:trHeight w:val="400"/>"#));
    assert!(new[2].contains("<w:vMerge/>") && !new[2].contains("w14:paraId=\"0C000002\""));

    let mut file = Changed::new();
    file.edit(|tx| {
        let column = tx.doc().table(table).unwrap().columns[2].id;
        tx.remove_columns(table, &[column])
    });
    let now = file.save();
    let new = rows(&now[BODY]);
    assert!(new.iter().all(|row| count(row, "<w:tc>") == 2));
    assert!(!new[0].contains("gridSpan") && new[0].contains(r#"w:fill="D9E2F3""#));
    assert!(new[1].contains(r#"<w:left w:w="200" w:type="dxa"/>"#));
    assert_eq!(
        count(
            cut(&now[BODY], "<w:tblGrid>", "</w:tblGrid>"),
            "<w:gridCol "
        ),
        2
    );
}

#[test]
fn content_controls_stay_around_their_text() {
    let mut file = Changed::new();
    let at = file.after("张");
    file.edit(|tx| tx.insert_text(at, "小"));
    let now = file.save();
    let own = paragraph(&now[BODY], "姓名：");
    let control = cut(own, "<w:sdt>", "</w:sdt>");
    assert!(control.contains("张小三") && control.contains(r#"<w:tag w:val="name"/>"#));
}

#[test]
fn lists_and_styles_change_in_their_parts() {
    let mut file = Changed::new();
    let (id, next) = (file.find("第一条"), file.find("第二条"));
    file.edit(|tx| {
        let list = tx.define_list(ListDef::bullet())?;
        tx.set_list(next, Some(ListRef { list, level: 1 }))
    });
    let now = file.save();
    assert_eq!(file.changed(&now), set(&[BODY, "word/numbering.xml"]));
    let (own, old) = (
        &now["word/numbering.xml"],
        &file.before["word/numbering.xml"],
    );
    let first = cut(old, "<w:abstractNum ", "</w:abstractNum>");
    assert!(own.contains(first) && own.contains(cut(old, "<w:num ", "</w:num>")));
    assert!(paragraph(&now[BODY], "第二条").contains(r#"<w:ilvl w:val="1"/><w:numId w:val="2"/>"#));
    assert_eq!(
        paragraph(&now[BODY], "第一条"),
        paragraph(&file.before[BODY], "第一条")
    );

    let mut file = Changed::new();
    file.edit(|tx| {
        let mut style = tx.doc().styles().get(&StyleId::heading(1)).unwrap().clone();
        style.run.font_size = Some(16.0);
        tx.set_style(style)?;
        let mut style = Style::paragraph(StyleId::new("正文加粗"), "正文加粗");
        style.based_on = Some(StyleId::NORMAL);
        style.run.bold = Some(true);
        tx.set_style(style)?;
        tx.set_paragraph_style(id, StyleId::new("正文加粗"))
    });
    let now = file.save();
    assert_eq!(file.changed(&now), set(&[BODY, "word/styles.xml"]));
    let own = &now["word/styles.xml"];
    let heading = cut(
        own,
        r#"<w:style w:type="paragraph" w:styleId="1">"#,
        "</w:style>",
    );
    assert!(
        heading.contains(r#"<w:sz w:val="32"/>"#) && heading.contains(r#"<w:kern w:val="44"/>"#)
    );
    assert!(heading.contains(r#"<w:link w:val="10"/>"#));
    let new = cut(
        own,
        r#"<w:style w:type="paragraph" w:customStyle="1" w:styleId="正文加粗">"#,
        "</w:style>",
    );
    assert!(new.contains(r#"<w:basedOn w:val="a"/>"#), "{new}");
    assert!(own.contains("<w:latentStyles "));
    assert_eq!(
        count(own, "<w:style "),
        count(&file.before["word/styles.xml"], "<w:style ") + 1
    );
}

/// Word lists the styles that are said to be quick. Where none is, a new
/// one must not become the only one there is to choose.
#[test]
fn a_file_that_lists_no_styles_does_not_start_to() {
    let bytes = rich_with(&[("word/styles.xml", "<w:qFormat/>", "")], &[]);
    let mut file = Changed::from(bytes.clone());
    let id = file.find("第一条");
    file.edit(|tx| tx.set_paragraph_style(id, StyleId::heading(3)));
    let now = file.save();
    let own = &now["word/styles.xml"];
    let heading = cut(own, r#"w:styleId="Heading3">"#, "</w:style>");
    assert!(!own.contains("<w:qFormat/>") && !heading.contains("<w:uiPriority "));
    let back = import(&export(&file.doc).unwrap()).unwrap().document;
    for style in back.styles().iter() {
        let was = file.doc.styles().get(&style.id).unwrap();
        assert_eq!(style.listing, was.listing, "{}", style.name);
    }

    // As soon as one says so for itself, all have to.
    let mut file = Changed::from(bytes);
    let mut hidden = file.doc.styles().get(&StyleId::heading(1)).unwrap().clone();
    hidden.listing = Some(StyleListing {
        quick: false,
        ..hidden.listing()
    });
    file.edit(|tx| tx.set_style(hidden));
    let back = import(&export(&file.doc).unwrap()).unwrap().document;
    for style in back.styles().iter() {
        let was = file.doc.styles().get(&style.id).unwrap();
        assert_eq!(style.listing().quick, was.listing().quick, "{}", style.name);
    }
}

#[test]
fn sections_keep_what_kernova_does_not_set() {
    let mut file = Changed::new();
    let first = file.doc.section_spans()[0].id;
    file.edit(|tx| {
        tx.update_section(first, |section| section.page.margins.top = 36.0)?;
        tx.update_section(SectionId::LAST, |section| {
            let page = &mut section.page;
            std::mem::swap(&mut page.width, &mut page.height);
        })
    });
    let now = file.save();
    assert_eq!(file.changed(&now), set(&[BODY]));
    let own = paragraph(&now[BODY], "第一节到此为止");
    assert!(own.contains(r#"<w:pgMar w:top="720" w:right="1800""#));
    assert!(own.contains(r#"<w:cols w:num="2" w:space="425"/>"#) && own.contains("<w:footnotePr>"));
    let last = &now[BODY][now[BODY].rfind("<w:sectPr").unwrap()..];
    assert!(
        last.contains(r#"<w:pgSz w:w="11906" w:h="16838"/>"#),
        "{last}"
    );
    assert!(last.contains("<w:pgBorders "));

    // Without the break there is one section, with what the second says.
    let mut file = Changed::new();
    file.edit(|tx| tx.remove_section_break(first));
    let now = file.save();
    assert_eq!(count(&now[BODY], "<w:sectPr"), 1);
    assert!(!now.contains_key("word/header1.xml") && !now.contains_key("word/footer1.xml"));
    assert!(!now["[Content_Types].xml"].contains("header1"));
}

#[test]
fn headers_and_footers_have_parts_of_their_own() {
    let mut file = Changed::new();
    let first = file.doc.section_spans()[0].id;
    file.edit(|tx| {
        let style = tx.page_text_style(PageEdge::Header)?;
        let text = vec![plain("双数页").with_style(style)];
        tx.add_page_story(first, PageEdge::Header, PageKind::Even, text)?;
        tx.update_settings(|settings| settings.different_even_pages = true)
    });
    let now = file.save();
    assert_eq!(
        file.changed(&now),
        set(&[
            "[Content_Types].xml",
            BODY,
            "word/_rels/document.xml.rels",
            "word/header3.xml",
            "word/settings.xml",
        ])
    );
    let own = &now["word/header3.xml"];
    assert!(
        own.contains("xmlns:w=") && own.contains(r#"<w:pStyle w:val="a3"/>"#),
        "{own}"
    );
    let settings = &now["word/settings.xml"];
    assert_eq!(
        settings.replace("<w:evenAndOddHeaders/>", ""),
        file.before["word/settings.xml"]
    );
    let place = settings.find("<w:evenAndOddHeaders/>").unwrap();
    assert!(settings[..place].ends_with(r#"<w:defaultTabStop w:val="420"/>"#));

    // The page number of a footer is one, and typing beside it keeps it.
    let mut file = Changed::new();
    let footer = file
        .doc
        .section(first)
        .unwrap()
        .footers
        .get(PageKind::Usual);
    let id = file
        .doc
        .story(footer.unwrap())
        .unwrap()
        .iter()
        .next()
        .unwrap()
        .id;
    file.edit(|tx| tx.insert_text(Position::new(id, 0), "第 "));
    let now = file.save();
    assert_eq!(file.changed(&now), set(&["word/footer1.xml"]));
    assert!(now["word/footer1.xml"].contains(r"PAGE   \* MERGEFORMAT"));
    assert!(now["word/footer1.xml"].contains("Page Numbers (Bottom of Page)"));
}

#[test]
fn new_text_fields_and_paragraphs_are_like_those_beside_them() {
    let mut file = Changed::new();
    let at = file.after("普通的字");
    file.edit(|tx| {
        let field = Field {
            kind: FieldKind::PageNumber,
            format: None,
        };
        tx.insert_field(at, field)?;
        tx.split_block(at).map(|_| ())
    });
    let now = file.save();
    assert_eq!(file.changed(&now), set(&[BODY]));
    let first = paragraph(&now[BODY], "普通的字");
    let second = paragraph(&now[BODY], "发光的字");
    assert_ne!(first, second);
    for own in [first, second] {
        assert!(own.contains(r#"w:firstLineChars="200""#), "{own}");
    }
    assert!(second.contains(" PAGE "), "{second}");
    // Only one of them is the paragraph that was there.
    assert_eq!(count(&now[BODY], r#"w14:paraId="0A000004""#), 1);
}

#[test]
fn properties_change_in_place() {
    let mut file = Changed::new();
    file.edit(|tx| {
        let mut meta = tx.doc().meta().clone();
        meta.title = Some("完工报告".into());
        tx.set_meta(meta)
    });
    let now = file.save();
    assert_eq!(file.changed(&now), set(&["docProps/core.xml"]));
    let expected = file.before["docProps/core.xml"].replace("开工报告", "完工报告");
    assert_eq!(now["docProps/core.xml"], expected);
}

const MAIN: &str =
    "application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml";
const MACROS: &str = "application/vnd.ms-word.document.macroEnabled.main+xml";

fn with_macros() -> Vec<u8> {
    let project = r#"</Types>"#;
    let types = r#"<Override PartName="/word/vbaProject.bin" ContentType="application/vnd.ms-office.vbaProject"/><Override PartName="/word/vbaData.xml" ContentType="application/vnd.ms-word.vbaData+xml"/></Types>"#;
    let rel = r#"<Relationship Id="rId99" Type="http://schemas.microsoft.com/office/2006/relationships/vbaProject" Target="vbaProject.bin"/></Relationships>"#;
    rich_with(
        &[
            ("[Content_Types].xml", project, types),
            ("[Content_Types].xml", MAIN, MACROS),
            ("word/_rels/document.xml.rels", "</Relationships>", rel),
        ],
        &[
            ("word/vbaProject.bin", "macros"),
            (
                "word/_rels/vbaProject.bin.rels",
                r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.microsoft.com/office/2006/relationships/wordVbaData" Target="vbaData.xml"/></Relationships>"#,
            ),
            (
                "word/vbaData.xml",
                r#"<wne:vbaSuppData xmlns:wne="http://schemas.microsoft.com/office/word/2006/wordml"/>"#,
            ),
        ],
    )
}

#[test]
fn macros_stay_in_a_file_that_may_have_them() {
    let bytes = with_macros();
    let mut file = Changed::from(bytes.clone());
    assert!(has_macros(&file.doc) && !has_macros(&Changed::new().doc));
    assert!(
        import(&bytes)
            .unwrap()
            .kept
            .contains(&"宏（不会运行）".to_owned())
    );
    let at = file.after("普通的");
    file.edit(|tx| tx.insert_text(at, "三个"));
    let kept = export_as(&file.doc, FileKind::MacroDocument).unwrap();
    let kept = unpack(&kept.bytes);
    assert_eq!(file.changed(&kept), set(&[BODY]));

    let plain = unpack(&export_as(&file.doc, FileKind::Document).unwrap().bytes);
    assert!(!plain.keys().any(|name| name.contains("vba")));
    let types = &plain["[Content_Types].xml"];
    assert!(types.contains(MAIN) && !types.contains("macroEnabled") && !types.contains("vba"));
}

#[test]
fn a_signature_goes_with_the_first_change() {
    let types = r#"<Override PartName="/_xmlsignatures/origin.sigs" ContentType="application/vnd.openxmlformats-package.digital-signature-origin"/><Override PartName="/_xmlsignatures/sig1.xml" ContentType="application/vnd.openxmlformats-package.digital-signature-xmlsignature+xml"/></Types>"#;
    let rel = r#"<Relationship Id="rId9" Type="http://schemas.openxmlformats.org/package/2006/relationships/digital-signature/origin" Target="_xmlsignatures/origin.sigs"/></Relationships>"#;
    let bytes = rich_with(
        &[
            ("[Content_Types].xml", "</Types>", types),
            ("_rels/.rels", "</Relationships>", rel),
        ],
        &[
            ("_xmlsignatures/origin.sigs", ""),
            (
                "_xmlsignatures/_rels/origin.sigs.rels",
                r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/package/2006/relationships/digital-signature/signature" Target="sig1.xml"/></Relationships>"#,
            ),
            (
                "_xmlsignatures/sig1.xml",
                r#"<Signature xmlns="http://www.w3.org/2000/09/xmldsig#"/>"#,
            ),
        ],
    );
    let doc = import(&bytes).unwrap().document;
    let same: Exported = export_as(&doc, FileKind::Document).unwrap();
    assert!(!same.signature_removed && same.bytes == bytes);
    let mut file = Changed::from(bytes);
    let at = file.after("普通的");
    file.edit(|tx| tx.insert_text(at, "三个"));
    let exported = export_as(&file.doc, FileKind::Document).unwrap();
    assert!(exported.signature_removed);
    assert!(
        !unpack(&exported.bytes)
            .keys()
            .any(|name| name.contains("signature"))
    );
}

#[test]
fn text_from_another_file_brings_what_can_come() {
    // Its pictures come as pictures; what only this file has does not.
    let other = import(&rich_with(&[(BODY, "普通的字", "别处的字")], &[]))
        .unwrap()
        .document;
    let mut file = Changed::new();
    let at = file.find("第一节到此为止");
    let first = file.find("第一条");
    let before = file.doc.index_of(first).unwrap();
    file.edit(|tx| {
        let mut copies = Vec::new();
        for (_, own) in other.paragraphs().skip(3).take(3) {
            let mut own = own.clone();
            own.retain_comments(|_| false);
            for run in &mut own.runs {
                run.props = RunProps {
                    image: None,
                    ..run.props.clone()
                };
                run.text.retain(|ch| ch != '\u{fffc}');
            }
            own.runs.retain(|run| !run.text.is_empty());
            copies.push(own);
        }
        tx.insert_paragraphs(Some(at), copies)
    });
    assert_eq!(file.doc.index_of(first), Some(before));
    let now = file.save();
    assert_eq!(count(&now[BODY], "别处的字"), 1);
    assert!(paragraph(&now[BODY], "别处的字").contains("<w:b/>"));
}

#[test]
fn styles_that_are_only_named_are_not_made_up() {
    // The file has text in a style it does not have.
    let bytes = rich_with(
        &[(
            "word/styles.xml",
            r#"w:styleId="TOC1""#,
            r#"w:styleId="TOC9""#,
        )],
        &[],
    );
    let doc = import(&bytes).unwrap().document;
    assert!(export(&doc).unwrap() == bytes);
    let mut file = Changed::from(bytes);
    let at = file.find("第一条");
    file.edit(|tx| {
        tx.set_style(Style::paragraph(StyleId::new("TOC1"), "我的目录"))?;
        tx.set_paragraph_style(at, StyleId::new("TOC1"))
    });
    let now = file.save();
    // The new one is not to be that of the other text.
    let own = paragraph(&now[BODY], "第一条");
    assert!(
        own.contains("<w:pStyle ") && !own.contains(r#"w:val="TOC1""#),
        "{own}"
    );
}

#[test]
fn changing_group_keeps_the_original_picture_metadata() {
    use kernova_document::{PicturePlacement, PictureWrap};
    let mut file = Changed::new();
    for group in [41, 97, 0] {
        let at = file.before("图片");
        let range = Range::new(Position::new(at.block, 0), at);
        let mut pos = PicturePlacement::on_page(24., 18., PictureWrap::Square);
        pos.group = group;
        file.edit(|tx| tx.format_text(range, |p| p.image.as_mut().unwrap().placement = Some(pos)));
        let (next, _) = export_source(&file.doc).unwrap().unwrap();
        file = Changed::from(next.bytes);
        let drawing = paragraph(&file.before[BODY], "图片</w:t>");
        assert!(drawing.contains(r#"descr="说明 2""#));
        assert_eq!(
            drawing.matches("[Kernova-group-").count(),
            usize::from(group != 0)
        );
        let reloaded = file
            .doc
            .paragraph(at.block)
            .unwrap()
            .runs
            .iter()
            .find_map(|r| r.props.image.as_ref())
            .unwrap();
        assert_eq!(reloaded.placement.unwrap().group, group);
    }
}

#[test]
fn native_picture_group_preserves_offsets_and_individual_edits() {
    use kernova_document::{PicturePlacement, PictureWrap};
    let mut doc = Document::new();
    let start = doc.start();
    let (edge, _) = doc
        .edit(Origin::User, |tx| {
            let image = tx.add_image(png())?;
            let place = |x, y| {
                let mut p = PicturePlacement::on_page(x, y, PictureWrap::Square);
                p.group = 44;
                Some(p)
            };
            let middle = tx.insert_image(
                start,
                InlineImage {
                    image,
                    width: 100.,
                    height: 50.,
                    placement: place(97., 42.),
                },
            )?;
            let end = tx.insert_image(
                middle,
                InlineImage {
                    image,
                    width: 75.,
                    height: 64.,
                    placement: place(12., 130.),
                },
            )?;
            tx.insert_text(end, "图注")?;
            Ok(middle)
        })
        .unwrap();
    let bytes = export(&doc).unwrap();
    let xml = common::part(&bytes, BODY).unwrap();
    assert!(xml.contains("<wpg:wgp"), "{xml}");
    assert_eq!(xml.matches("<wp:anchor ").count(), 1);
    assert_eq!(xml.matches("<pic:pic").count(), 2);
    assert!(xml.contains(r#"<a:off x="1079500" y="0""#));
    let mut imported = import(&bytes).unwrap().document;
    let read = |d: &Document| {
        d.paragraphs()
            .flat_map(|(_, p)| &p.runs)
            .filter_map(|r| r.props.image.as_deref().copied())
            .collect::<Vec<_>>()
    };
    let original = read(&doc);
    assert_eq!(original, read(&imported));
    assert_eq!(export(&imported).unwrap(), bytes);
    let first = imported.start();
    let cut = Position::new(first.block, edge.offset);
    imported
        .edit(Origin::User, |tx| {
            tx.format_text(Range::new(first, cut), |r| {
                r.image.as_mut().unwrap().width = 121.;
            })
        })
        .unwrap();
    let edited = export(&imported).unwrap();
    let xml = common::part(&edited, BODY).unwrap();
    assert!(xml.contains("<wpg:wgp"), "{xml}");
    let mut reread = import(&edited).unwrap().document;
    let items = read(&reread);
    assert_eq!(items[0].width, 121.);
    assert_eq!(items[1], original[1]);
    assert_eq!(items[0].placement, original[0].placement);
    let first = reread.start();
    let cut = Position::new(first.block, edge.offset);
    reread
        .edit(Origin::User, |tx| {
            tx.format_text(Range::new(first, cut), |r| {
                r.image.as_mut().unwrap().placement.as_mut().unwrap().group = 0;
            })
        })
        .unwrap();
    let separate = export(&reread).unwrap();
    let xml = common::part(&separate, BODY).unwrap();
    assert!(!xml.contains("<wpg:wgp"));
    assert_eq!(xml.matches("<wp:anchor ").count(), 2);
    assert_eq!(read(&import(&separate).unwrap().document).len(), 2);
}
