//! Round trips between Markdown and documents.

use kernova_document::{
    Document, DocumentBuilder, ListDef, ListId, ListKind, ListRef, Paragraph, Run, RunProps,
    StyleId,
};
use kernova_markdown::{export, import};

/// Markdown samples covering every mapping rule.
const CORPUS: &[&str] = &[
    "# Heading\n\nA paragraph with *emphasis*, **strong**, ~~struck~~ and `code`.\n",
    "Setext 1\n========\n\nSetext 2\n--------\n\n### ATX with closing ###\n",
    "Line one\nsoft broken\nline three  \nhard break\\\nanother\n",
    "> A quote\n> continues\n>\n> > nested\n>\n> # quoted heading\n\nafter\n",
    "```rust\nfn main() {\n    println!(\"```\");\n}\n```\n\n    indented code\n\n~~~\n~~~ tilde\n~~~\n",
    "para\n\n---\n\n***\n\n___\n",
    "- one\n- two\n  - nested\n    1. deep\n    2. deeper\n- three\n\n1. a\n1. b\n\n7. seven\n8. eight\n",
    "- tight\n- list\n\n<!-- -->\n\n- second\n- list\n",
    "- loose\n\n- list\n\n  with continuation\n\n  ```\n  code in item\n  ```\n- last\n",
    "1. first\n\n   > quote in item\n\n2. second\n",
    "- [ ] todo\n- [x] done\n- [ ]\n",
    "- \n- empty items\n-\n",
    "- - nested at once\n  - more\n",
    "* star\n+ plus\n- dash\n",
    "1. one\n1) paren\n",
    "[link](http://example.com) and [**bold link**](/a \"title\") and <https://auto.link> and <me@example.com>\n",
    "[`code link`](u) [a](<with space>) [b](w(x)y) [c](c:\\\\dir)\n",
    "`` a`b `` and ` `` ` and `  padded  `\n",
    "Escapes: \\* \\_ \\` \\[ \\] \\< \\\\ \\# \\~ &amp; &copy; &#32;x\n",
    "\\# not heading\n\n\\- not list\n\n1\\. not list\n\n\\> not quote\n",
    "a*b*c a**b**c a_b_c snake_case_name\n",
    "***bold italic*** **bold *nested* bold** *italic **nested** italic*\n",
    "| Name | Value |\n|------|------:|\n| a | 1 |\n| **b** | `2` |\n",
    "![alt text](img.png) and [![linked](i.png)](http://l)\n",
    "<div>\n  <p>raw</p>\n</div>\n\nInline <span>html</span>.\n",
    "Footnote[^1].\n\n[^1]: The note.\n",
    "---\ntitle: Sample\nauthor: Ann\nkeywords: [a, b]\ndate: 2024\n---\n\n# Body\n",
    // Chinese.
    "# 第一章 总则\n\n中文段落在 Markdown 里\n经常换行，换行处\n不应插入空格。\n\n**注意：**这是重点。\n",
    "这是“**引用**”文字，以及`代码`和[链接](http://example.cn)。\n\n> 引用的中文\n> 第二行\n",
    "1. 第一项\n2. 第二项\n   - 子项一\n   - 子项二\n3. 第三项\n\n- [ ] 待办\n- [x] 已完成\n",
    "---\ntitle: 关于印发《管理办法》的通知\nauthor: 办公室\n---\n\n关于印发\\\n管理办法的通知\n===\n\n各部门：\n\n　　现将有关事项通知如下。\n",
    "范围：3~5天，比例 1:2，路径 C:\\Windows，标签 #重要\n",
    "日本語の文章も\n改行されます。한국어는\n띄어쓰기를 합니다.\n",
    // Awkward cases.
    "**a**b ~~**c**~~ x**`y`**z a**~~b~~**c\n",
    "*a **b* c**\n",
    "**bold\nacross lines**\n",
    "- a\n  -\n- b\n\n  2. c\n",
    "> - quoted list\n>   - nested\n> \n> text\n",
    "Text ending with backslash\\\n",
    "  leading spaces\n\n\tleading tab\n",
    "",
    "\n\n\n",
];

fn assert_fixed_point(md: &str) {
    let once = export(&import(md).document);
    let twice = export(&import(&once).document);
    assert_eq!(
        once, twice,
        "not a fixed point for {md:?}\nfirst export:\n{once}"
    );
}

#[test]
fn exporting_imported_markdown_is_a_fixed_point() {
    for md in CORPUS {
        assert_fixed_point(md);
    }
}

#[test]
fn exported_markdown_is_clean() {
    for md in CORPUS {
        let out = export(&import(md).document);
        assert!(
            out.is_empty() || (out.ends_with('\n') && !out.ends_with("\n\n")),
            "{out:?}"
        );
        assert!(!out.contains("\n\n\n"), "{out:?}");
        for line in out.lines() {
            assert!(
                !line.ends_with(' ') || line.trim().is_empty() || md.contains("```"),
                "{line:?} in {out:?}"
            );
        }
    }
}

#[test]
fn chinese_sample_reads_and_writes_cleanly() {
    let md = CORPUS.iter().find(|md| md.starts_with("# 第一章")).unwrap();
    let doc = import(md).document;
    let texts: Vec<String> = doc.paragraphs().map(|(_, p)| p.text()).collect();
    assert_eq!(
        texts,
        [
            "第一章 总则",
            "中文段落在 Markdown 里经常换行，换行处不应插入空格。",
            // CommonMark does not read this as bold: the closing `**` follows
            // punctuation and precedes a letter.
            "**注意：**这是重点。",
        ]
    );
    assert_eq!(
        export(&doc),
        "# 第一章 总则\n\n中文段落在 Markdown 里经常换行，换行处不应插入空格。\n\n\\*\\*注意：\\*\\*这是重点。\n"
    );
}

#[test]
fn official_document_sample() {
    let md = CORPUS.iter().find(|md| md.contains("管理办法")).unwrap();
    let imported = import(md);
    let doc = &imported.document;
    assert!(imported.warnings.is_empty());
    assert_eq!(
        doc.meta().title.as_deref(),
        Some("关于印发《管理办法》的通知")
    );
    let paragraphs: Vec<&Paragraph> = doc.paragraphs().map(|(_, p)| p).collect();
    assert_eq!(paragraphs[0].style, StyleId::heading(1));
    assert_eq!(paragraphs[0].text(), "关于印发\n管理办法的通知");
    assert_eq!(paragraphs[2].text(), "　　现将有关事项通知如下。");
    assert_eq!(export(doc), *md);
}

#[test]
fn escaped_text_reads_back() {
    let texts = [
        r"a*b*c _d_ `e` [f](g) <h> \i ~j~ ~~k~~",
        "# hash\n> gt\n- dash\n+ plus\n1. one\n2) two\n===\n---\n***\n```\n~~~",
        "&amp; &#32; &#x41; &copy; AT&T",
        "|a|b|\n|-|-|",
        "![not an image](x) [^1] [x]: /url",
        "<div>not html</div> <https://not.a.link>",
        "C:\\path\\to\\file \\\\server",
        "范围：3~5天，比例 1:2，`代码` *星号* _下划线_",
        "trailing hashes ##",
        "tab\tseparated\tcells",
    ];
    for text in texts {
        for style in [
            StyleId::NORMAL,
            StyleId::QUOTE,
            StyleId::heading(1),
            StyleId::heading(3),
        ] {
            let mut builder = Document::builder();
            builder.push(Paragraph::with_text(text).with_style(style.clone()));
            let doc = builder.build();
            let out = export(&doc);
            let back = import(&out).document;
            let (_, p) = back.paragraphs().next().unwrap();
            let expected = if style == StyleId::heading(3) {
                text.replace('\n', " ")
            } else {
                text.to_owned()
            };
            assert_eq!(p.text(), expected, "{style} {out:?}");
            assert_eq!(p.style, style, "{out:?}");
            assert_eq!(back.paragraphs().count(), 1, "{out:?}");
        }
    }
}

// ---------------------------------------------------------------------------
// Documents within the Markdown subset.

type CharAttrs = (char, bool, bool, bool, bool, Option<String>);

fn char_attrs(paragraph: &Paragraph) -> Vec<CharAttrs> {
    paragraph
        .runs
        .iter()
        .flat_map(|run| {
            let p = &run.props;
            run.text.chars().map(move |c| {
                (
                    c,
                    p.bold == Some(true),
                    p.italic == Some(true),
                    p.strikethrough == Some(true),
                    // A line break cannot be code: code spans end before it.
                    c != '\n' && p.style.as_ref() == Some(&StyleId::INLINE_CODE),
                    p.link.clone(),
                )
            })
        })
        .collect()
}

/// What a paragraph's Markdown preserves: text, style, list kind and level,
/// and each character's formatting.
type Shape = (StyleId, Option<(ListKind, u8)>, Vec<CharAttrs>);

fn shape(doc: &Document) -> Vec<Shape> {
    doc.paragraphs()
        .map(|(_, p)| {
            let list = p
                .list
                .map(|list| (doc.list(list.list).unwrap().kind, list.level));
            // The Hyperlink style comes with the link; the exporter writes
            // only the link.
            (p.style.clone(), list, char_attrs(p))
        })
        .collect()
}

fn assert_preserved(doc: &Document) {
    let out = export(doc);
    let back = import(&out).document;
    let (want, got) = (shape(doc), shape(&back));
    assert_eq!(want.len(), got.len(), "paragraph count differs for\n{out}");
    for (i, (want, got)) in want.iter().zip(&got).enumerate() {
        assert_eq!(want, got, "paragraph {i} differs in\n{out}");
    }
    assert_eq!(export(&back), out);
}

fn props(f: impl FnOnce(&mut RunProps)) -> RunProps {
    let mut props = RunProps::default();
    f(&mut props);
    props
}

fn item(list: ListId, level: u8) -> Paragraph {
    Paragraph::new().with_list(ListRef { list, level })
}

#[test]
fn documents_in_the_markdown_subset_survive_a_round_trip() {
    let mut b = Document::builder();
    let bullets = b.add_list(ListDef::bullet());
    let numbers = b.add_list(ListDef::ordered(1));
    let nested = b.add_list(ListDef::ordered(4));
    let link = |url: &str| {
        props(|p| {
            p.style = Some(StyleId::HYPERLINK);
            p.link = Some(url.into());
        })
    };
    let bold = props(|p| p.bold = Some(true));
    let italic = props(|p| p.italic = Some(true));
    let strike = props(|p| p.strikethrough = Some(true));
    let code = props(|p| p.style = Some(StyleId::INLINE_CODE));
    let mut code_link = link("https://docs.rs");
    code_link.style = Some(StyleId::INLINE_CODE);
    b.push(Paragraph::with_text("文档标题").with_style(StyleId::heading(1)))
        .push(
            Paragraph::new()
                .with_run(Run::new("Plain, "))
                .with_run(Run::styled("bold", bold.clone()))
                .with_run(Run::new(", "))
                .with_run(Run::styled("italic", italic.clone()))
                .with_run(Run::new(", "))
                .with_run(Run::styled("struck", strike.clone()))
                .with_run(Run::new(", "))
                .with_run(Run::styled("x = `y` * 2", code.clone()))
                .with_run(Run::new(" and "))
                .with_run(Run::styled(
                    "a link",
                    link("https://example.com/a_b?c=1&d=(2)"),
                ))
                .with_run(Run::new(" with "))
                .with_run(Run::styled("code", code_link))
                .with_run(Run::new(".")),
        )
        .push(
            Paragraph::new()
                .with_run(Run::new("中文"))
                .with_run(Run::styled("加粗", bold.clone()))
                .with_run(Run::new("和"))
                .with_run(Run::styled("斜体", italic.clone()))
                .with_run(Run::new("，"))
                .with_run(Run::styled("注意", bold.clone()))
                .with_run(Run::new("：*星号* 与 _下划线_ 原样保留。\n第二行")),
        )
        .push(Paragraph::with_text("Two\nlines").with_style(StyleId::heading(2)))
        .push(Paragraph::with_text("Quoted *text*").with_style(StyleId::QUOTE))
        .push(Paragraph::with_text("Second quote paragraph").with_style(StyleId::QUOTE))
        .push(
            Paragraph::with_text("fn main() {\n    let s = \"```\";\n}\n")
                .with_style(StyleId::CODE_BLOCK),
        )
        .push(Paragraph::new().with_style(StyleId::HORIZONTAL_RULE))
        .push(item(bullets, 0).with_run(Run::new("first")))
        .push(item(bullets, 1).with_run(Run::new("nested bullet")))
        .push(item(nested, 2).with_run(Run::new("numbered from four")))
        .push(item(nested, 2).with_run(Run::new("five")))
        .push(item(bullets, 0).with_run(Run::new("☐ task")))
        .push(
            item(bullets, 0)
                .with_run(Run::styled("☑ done", bold.clone()))
                .with_run(Run::new(" item")),
        )
        .push(Paragraph::with_text("Between lists"))
        .push(item(numbers, 0).with_run(Run::new("one")))
        .push(item(numbers, 0).with_run(Run::new("- not a nested list")))
        .push(item(numbers, 0))
        .push(
            item(numbers, 0)
                .with_run(Run::new("Item heading"))
                .with_style(StyleId::heading(3)),
        )
        .push(
            item(numbers, 0)
                .with_run(Run::new("code\nin item"))
                .with_style(StyleId::CODE_BLOCK),
        )
        .push(
            item(numbers, 0)
                .with_run(Run::new("quoted item"))
                .with_style(StyleId::QUOTE),
        )
        .push(
            Paragraph::with_text("1. Not a list\n# not a heading\n> not a quote")
                .with_style(StyleId::QUOTE),
        )
        .push(Paragraph::with_text("Tabs\tand\ttabs"));
    let doc = b.build();
    let shape = shape(&doc);
    // The task item's checkbox loses its bold; everything else survives.
    let out = export(&doc);
    let back = import(&out).document;
    let mut back_shape = self::shape(&back);
    back_shape[13].2[0].1 = true;
    back_shape[13].2[1].1 = true;
    assert_eq!(shape.len(), back_shape.len(), "{out}");
    for (i, (want, got)) in shape.iter().zip(&back_shape).enumerate() {
        assert_eq!(want, got, "paragraph {i} in\n{out}");
    }
    assert_eq!(export(&back), out);
}

#[test]
fn lists_keep_kind_level_and_numbers() {
    let mut b = Document::builder();
    let a = b.add_list(ListDef::ordered(1));
    let c = b.add_list(ListDef::bullet());
    let d = b.add_list(ListDef::bullet());
    let e = b.add_list(ListDef::ordered(3));
    for (list, level) in [
        (a, 0),
        (a, 1),
        (a, 1),
        (a, 2),
        (a, 0),
        (a, 1),
        (c, 0),
        (d, 0),
        (e, 0),
        (e, 1),
        (e, 0),
    ] {
        b.push(item(list, level).with_run(Run::new(format!("{list} {level}"))));
    }
    let doc = b.build();
    assert_preserved(&doc);
    assert_eq!(
        export(&doc),
        "1. l1 0\n   1. l1 1\n   2. l1 1\n      1. l1 2\n2. l1 0\n   1. l1 1\n\n- l2 0\n\n* l3 0\n\n3. l4 0\n\n   3. l4 1\n4. l4 0\n"
    );
}

#[test]
fn metadata_survives_a_round_trip() {
    let mut b = Document::builder();
    b.meta.title = Some("Title: with colon".into());
    b.meta.author = Some("作者".into());
    b.meta.subject = Some("Subject".into());
    b.meta.description = Some("Two\nlines".into());
    b.meta.keywords = Some("a, b".into());
    let doc = b.build();
    let back = import(&export(&doc));
    assert_eq!(back.document.meta(), doc.meta());
    assert!(back.warnings.is_empty());
}

// ---------------------------------------------------------------------------
// Randomized tests with a fixed seed.

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }

    fn chance(&mut self, percent: u64) -> bool {
        self.next() % 100 < percent
    }

    fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.below(items.len())]
    }
}

const BLOCK_PREFIXES: &[&str] = &[
    "",
    "",
    "",
    "",
    "# ",
    "## ",
    "> ",
    "> > ",
    "- ",
    "* ",
    "+ ",
    "1. ",
    "3) ",
    "  - ",
    "   1. ",
    "    ",
    "> - ",
    "- [ ] ",
    "- [x] ",
    "```",
    "~~~",
    "---",
    "***",
    "| a | b |",
    "|---|---|",
    "<div>",
    "\t",
    "=",
    "-",
    "[x]: /url",
    "[^1]: ",
    "    - ",
    "1.",
    "-  ",
    "   > ",
    "  ```",
    "- > ",
    "> 1. ",
    "  1. ",
    "      - ",
    "- # ",
    "1. ```",
    "> ```",
    "  | a |",
    "- <div>",
    "  ---",
    "  ===",
    "0. ",
    "10. ",
];

const FRAGMENTS: &[&str] = &[
    "word",
    "word",
    "text",
    "中文",
    "汉字",
    "，",
    "。",
    "“",
    "”",
    "：",
    "（",
    "）",
    "*",
    "**",
    "***",
    "_",
    "__",
    "~~",
    "~",
    "`",
    "``",
    "[",
    "]",
    "(",
    ")",
    "](http://x.com)",
    "](<a b>)",
    "<",
    ">",
    "&amp;",
    "&",
    "\\",
    "!",
    "#",
    " ",
    " ",
    " ",
    "  ",
    "1.",
    "-",
    "+",
    "=",
    "|",
    ":",
    "^",
    "<https://a.b>",
    "![img](i.png)",
    "<b>",
    "</b>",
    "a_b",
    "x",
    "注意：",
    "\u{3000}",
    "\t",
    "[^1]",
    "日本語",
    "한국",
    "'",
    "\"",
    ".",
    "--",
    "\\\n",
    "  \n",
    "{",
    "}",
    "$",
    "%",
    "@",
    "a@b.c",
];

fn random_markdown(rng: &mut Rng) -> String {
    let mut md = String::new();
    for _ in 0..rng.below(10) + 1 {
        md.push_str(rng.pick(BLOCK_PREFIXES));
        for _ in 0..rng.below(8) {
            md.push_str(rng.pick(FRAGMENTS));
        }
        md.push('\n');
        if rng.chance(30) {
            md.push('\n');
        }
    }
    md
}

#[test]
fn random_markdown_reaches_a_fixed_point() {
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    for _ in 0..4000 {
        let md = random_markdown(&mut rng);
        assert_fixed_point(&md);
    }
}

const WORDS: &[&str] = &[
    "plain",
    "word",
    "中文",
    "汉字词",
    "日本語",
    "a_b",
    "x*y",
    "`tick`",
    "[br]",
    "<tag>",
    "\\back",
    "~tilde~",
    "&amp;",
    "#hash",
    "1.",
    "-",
    "+",
    "=",
    "|pipe|",
    "“引号”",
    "注意：",
    "（括号）",
    "!",
    "end.",
    "C#",
    "AT&T",
    "!bang",
    "^caret",
    "**",
    "__",
    "全角\u{3000}空格",
    "tab\there",
];

const URLS: &[&str] = &[
    "http://x.com",
    "https://例子.cn/路径",
    "/rel(1)",
    "with space",
    "a@b.org",
    "",
];

fn random_props(rng: &mut Rng) -> RunProps {
    let mut props = RunProps::default();
    if rng.chance(25) {
        props.bold = Some(true);
    }
    if rng.chance(25) {
        props.italic = Some(true);
    }
    if rng.chance(15) {
        props.strikethrough = Some(true);
    }
    if rng.chance(15) {
        props.style = Some(StyleId::INLINE_CODE);
    }
    if rng.chance(15) {
        props.link = Some((*rng.pick(URLS)).to_owned());
        if props.style.is_none() {
            props.style = Some(StyleId::HYPERLINK);
        }
    }
    if rng.chance(10) {
        props.underline = Some(true);
    }
    props
}

/// The formatting the separator between two words gets: what both share,
/// so that every format covers whole words. The separator is never code,
/// so two code words are two code spans with a space between them.
fn shared(a: &RunProps, b: &RunProps) -> RunProps {
    let both =
        |x: Option<bool>, y: Option<bool>| (x == Some(true) && y == Some(true)).then_some(true);
    let link = if a.link == b.link {
        a.link.clone()
    } else {
        None
    };
    RunProps {
        bold: both(a.bold, b.bold),
        italic: both(a.italic, b.italic),
        strikethrough: both(a.strikethrough, b.strikethrough),
        style: link.is_some().then_some(StyleId::HYPERLINK),
        link,
        ..RunProps::default()
    }
}

/// A paragraph of words separated by spaces, each word formatted at random.
fn random_words(rng: &mut Rng) -> Paragraph {
    let mut paragraph = Paragraph::new();
    let mut previous: Option<RunProps> = None;
    for _ in 0..rng.below(6) + 1 {
        let props = random_props(rng);
        if let Some(previous) = &previous {
            let separator = if rng.chance(10) { "\n" } else { " " };
            paragraph.push(Run::styled(separator, shared(previous, &props)));
        }
        paragraph.push(Run::styled(*rng.pick(WORDS), props.clone()));
        previous = Some(props);
    }
    paragraph
}

fn random_document(rng: &mut Rng, formatted_words: bool) -> Document {
    let mut b: DocumentBuilder = Document::builder();
    let mut lists: Vec<ListId> = Vec::new();
    let mut level: Option<u8> = None;
    for _ in 0..rng.below(12) + 1 {
        let mut paragraph = if formatted_words {
            random_words(rng)
        } else {
            let mut p = Paragraph::new();
            for _ in 0..rng.below(6) {
                p.push(Run::styled(*rng.pick(FRAGMENTS), random_props(rng)));
            }
            p
        };
        let roll = rng.below(100);
        paragraph.style = match roll {
            0..=9 => StyleId::heading(rng.below(6) as u8 + 1),
            10..=12 => StyleId::TITLE,
            13..=22 => StyleId::QUOTE,
            23..=27 => StyleId::CODE_BLOCK,
            28..=30 => StyleId::HORIZONTAL_RULE,
            _ => StyleId::NORMAL,
        };
        if paragraph.style == StyleId::HORIZONTAL_RULE {
            paragraph.runs.clear();
        }
        if rng.chance(40) {
            // Levels go at most one deeper than the item before.
            let max = level.map_or(0, |l| (l + 1).min(8));
            let new_level = rng.below(usize::from(max) + 1) as u8;
            if lists.is_empty() || rng.chance(20) {
                let def = if rng.chance(50) {
                    ListDef::bullet()
                } else {
                    ListDef::ordered(rng.below(3) as u32)
                };
                lists.push(b.add_list(def));
            }
            let list = *rng.pick(&lists);
            paragraph.list = Some(ListRef {
                list,
                level: new_level,
            });
            level = Some(new_level);
        } else {
            level = None;
            if rng.chance(10) {
                paragraph.props.indent_left = Some(21.0 * (rng.below(3) as f32 + 1.0));
            }
        }
        b.push(paragraph);
    }
    b.build()
}

#[test]
fn random_documents_reach_a_fixed_point() {
    let mut rng = Rng(0x2545_F491_4F6C_DD1D);
    for _ in 0..3000 {
        let doc = random_document(&mut rng, false);
        let once = export(&doc);
        let twice = export(&import(&once).document);
        let summary: Vec<_> = doc
            .paragraphs()
            .map(|(_, p)| (p.style.to_string(), p.list, p.props.indent_left, &p.runs))
            .collect();
        assert_eq!(once, twice, "not a fixed point for {summary:?}");
    }
}

#[test]
fn random_documents_of_whole_words_round_trip() {
    let mut rng = Rng(0xD1B5_4A32_D192_ED03);
    for _ in 0..2000 {
        let doc = random_document(&mut rng, true);
        // Markdown has no empty paragraphs (other than list items and
        // rules), and keeps lists only in the shape it can nest.
        let representable = doc
            .paragraphs()
            .all(|(_, p)| !p.is_empty() || p.list.is_some() || p.style == StyleId::HORIZONTAL_RULE);
        if !representable {
            continue;
        }
        let out = export(&doc);
        let back = import(&out).document;
        let (want, got) = (shape(&doc), shape(&back));
        assert_eq!(
            want.len(),
            got.len(),
            "paragraph count differs for\n{out}\n{doc:#?}"
        );
        for (i, (want, got)) in want.iter().zip(&got).enumerate() {
            let text = |shape: &[CharAttrs]| shape.iter().map(|c| c.0).collect::<String>();
            let style = if want.0 == StyleId::TITLE {
                StyleId::heading(1)
            } else {
                want.0.clone()
            };
            assert_eq!(style, got.0, "style of paragraph {i} in\n{out}");
            assert_eq!(
                want.1.map(|l| l.0),
                got.1.map(|l| l.0),
                "list kind of paragraph {i} in\n{out}"
            );
            let heading = want.0.as_str().starts_with("Heading") || want.0 == StyleId::TITLE;
            if heading {
                continue;
            }
            assert_eq!(
                text(&want.2),
                text(&got.2),
                "text of paragraph {i} in\n{out}"
            );
            if want.0 != StyleId::CODE_BLOCK {
                // Bold, italic and strikethrough on whitespace cannot always
                // be written: a delimiter cannot stand next to a space.
                let visible = |shape: &[CharAttrs]| -> Vec<CharAttrs> {
                    shape
                        .iter()
                        .map(|c| {
                            if c.0.is_whitespace() {
                                (c.0, false, false, false, c.4, c.5.clone())
                            } else {
                                c.clone()
                            }
                        })
                        .collect()
                };
                assert_eq!(
                    visible(&want.2),
                    visible(&got.2),
                    "formatting of paragraph {i} in\n{out}"
                );
            }
        }
        assert_eq!(export(&back), out);
    }
}

#[test]
fn images_round_trip_as_data_urls() {
    let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
    png.extend_from_slice(&[0, 0, 0, 40, 0, 0, 0, 20, 8, 6, 0, 0, 0]);
    let url = format!(
        "data:image/png;base64,{}",
        kernova_document::base64::encode(&png)
    );
    let markdown = format!("前面 **加粗![]({url})图片** 后面\n\n![说明](images/missing.png)\n");
    let imported = kernova_markdown::import(&markdown);
    let doc = imported.document;
    assert_eq!(doc.images().len(), 1);
    let (_, picture) = doc.images().iter().next().unwrap();
    assert_eq!(&picture.bytes[..], &png[..]);
    let paragraphs: Vec<_> = doc.paragraphs().map(|(_, p)| p.clone()).collect();
    let (_, shown) = paragraphs[0].images().next().unwrap();
    // 40 × 20 pixels at 96 per inch.
    assert_eq!((shown.width, shown.height), (30.0, 15.0));
    // An image the importer cannot find keeps its alt text, with a warning.
    assert_eq!(paragraphs[1].text(), "说明");
    assert_eq!(imported.warnings.len(), 1);

    let exported = kernova_markdown::export(&doc);
    assert_eq!(
        exported,
        format!("前面 **加粗![]({url})图片** 后面\n\n说明\n")
    );
    let again = kernova_markdown::import(&exported).document;
    assert_eq!(kernova_markdown::export(&again), exported);

    // A loader finds images by their destination.
    let loaded = kernova_markdown::import_with("![](images/a.png)", &|path| {
        (path == "images/a.png").then(|| png.clone())
    });
    assert!(loaded.warnings.is_empty());
    assert_eq!(loaded.document.images().len(), 1);
}

#[test]
fn tables_round_trip() {
    let markdown = "前文\n\n| 姓名 | 分数 | 备注 |\n| --- | --: | --- |\n| 张三 | 90 | **好**<br>第二段 |\n| a\\|b | `x\\|y` |  |\n\n后文\n";
    let imported = kernova_markdown::import(markdown);
    assert!(imported.warnings.is_empty(), "{:?}", imported.warnings);
    let doc = imported.document;
    let texts: Vec<String> = doc.paragraphs().map(|(_, p)| p.text()).collect();
    assert_eq!(
        texts,
        [
            "前文",
            "姓名",
            "分数",
            "备注",
            "张三",
            "90",
            "好",
            "第二段",
            "a|b",
            "x|y",
            "",
            "后文"
        ]
    );
    let exported = kernova_markdown::export(&doc);
    assert_eq!(exported, markdown);
    assert_eq!(kernova_markdown::import(&exported).document, doc);
}
