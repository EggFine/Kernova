//! Saving into the file a document came from.
//!
//! The source is read once more, as it was, and compared with the document
//! as it is now. What is the same is not written: parts without a
//! difference keep their bytes, and in the others only the elements that
//! differ change. What Kernova does not know is never compared, so it
//! stays.
//!
//! Reading says for each letter of the text which element of the file shows
//! it. A paragraph that changed is made again from those elements, the
//! letters that stayed in the ones they were in; see [`weave`]. Around the
//! paragraphs, tables, sections and what else holds them are treated alike;
//! see [`arrange`].

mod arrange;
mod atoms;
mod base;
mod changes;
mod check;
mod comments;
mod lists;
mod marks;
mod names;
mod notes;
mod objects;
mod out;
mod people;
mod props;
mod ranges;
mod sections;
mod styles;
mod tables;
mod weave;

use names::numbers;

use crate::import::{is_macro, read};
use crate::vocab::{NS_A, REL_FOOTER, REL_HEADER, REL_THEME};
use crate::{DocxError, Exported, FileKind, theme};
use arrange::{Node, arrange};
use base::{Base, BaseText};
use changes::MoveNames;
use kernova_document::{
    BlockId, Document, ImageId, PageEdge, Paragraph, SourceFile, StoryId, StoryKind, StyleId,
    TableId,
};
use kernova_ooxml::edit::Editor;
use kernova_ooxml::tree::{Elem, Item, Scope, Tree};
use notes::Refs;
use out::{Out, Shared};
use props::FileIds;
use ranges::Thread;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use weave::{Weaver, Woven};

/// Writes a document into the file it came from, and tells the numbers
/// that what is in the file has in the document.
pub(crate) fn patch(
    now: &Document,
    source: &SourceFile,
    kind: Option<FileKind>,
) -> Result<(Exported, Vec<u64>), DocxError> {
    let now = &*now.for_file();
    let mut read = read(source.bytes(), true)?;
    // What the file says of people where it is to say nothing of them is
    // no difference.
    let is_unnamed = read.document.settings().remove_personal_information;
    if is_unnamed {
        read.unname();
    }
    let base = Base::new(&read, source.ids(), now);
    let now = &*base.with_rows_marked(now);
    let mut editor = Editor::open(source.bytes())?;
    let convert =
        kind.is_some_and(|kind| editor.content_type(&read.main) != Some(kind.content_type()));
    if let Some(kind) = kind.filter(|_| convert) {
        editor.set_content_type(&read.main, kind.content_type());
        if !kind.has_macros() {
            editor.unrelate(&read.main, |rel| is_macro(&rel.kind))?;
        }
    }
    let strict = (editor.relationships("")?.iter())
        .any(|rel| rel.kind.starts_with("http://purl.oclc.org/ooxml/"));
    let mut patch = Patch {
        now,
        base: &base,
        ids: Rc::new(FileIds {
            styles: read.styles.clone(),
            lists: base.lists.clone(),
            respaced: respaced(&read.document, now),
            ..FileIds::default()
        }),
        shared: Shared {
            editor,
            source: Editor::open(source.bytes())?,
            strict,
            media: HashMap::new(),
            last_drawing: 0,
            notes: Vec::new(),
            added: Default::default(),
            added_ids: Default::default(),
            last_note: [None; 2],
            main: read.main.clone(),
        },
        pictures: base.pictures(),
        texts: HashMap::new(),
        refs: (Refs::default(), Refs::default()),
        threads: HashMap::new(),
        moves: base.moves(),
    };
    let is_changed = patch.run()? || convert;
    let mut editor = patch.shared.editor;
    if now.settings().remove_personal_information && !is_unnamed {
        people::take_out(&mut editor, &read.main)?;
    }
    if is_changed {
        editor.sweep()?;
    }
    let edited = editor.finish()?;
    let mut ids = source.ids().to_vec();
    let mut look = None;
    if is_changed {
        let checked = check::check(source.bytes(), &edited.bytes, now)?;
        (ids, look) = (checked.ids, checked.look);
    } else if ids.is_empty() {
        ids = numbers(&read.document);
    }
    let exported = Exported {
        bytes: edited.bytes,
        signature_removed: edited.signature_removed,
        look_lost: look,
    };
    Ok((exported, ids))
}

/// The styles of a file that space their paragraphs otherwise now.
fn respaced(was: &Document, now: &Document) -> HashSet<StyleId> {
    let spacing = |doc: &Document, id: &StyleId| {
        let props = doc.styles().resolve_paragraph(id).paragraph;
        (props.space_before, props.space_after, props.line_spacing)
    };
    let ids = was.styles().iter().map(|style| &style.id);
    ids.filter(|id| spacing(was, id) != spacing(now, id))
        .cloned()
        .collect()
}

struct Patch<'p, 't> {
    now: &'p Document,
    base: &'p Base<'t>,
    ids: Rc<FileIds>,
    shared: Shared<'p>,
    pictures: HashMap<ImageId, String>,
    /// The parts of the headers and footers that are not from the file.
    texts: HashMap<StoryId, String>,
    /// What the texts of the file referred to, and what they do now.
    refs: (Refs, Refs),
    /// The marks that the threads of comments have in the body.
    threads: HashMap<StoryId, Thread>,
    moves: MoveNames,
}

/// The paragraphs of cells, by the cells' rows and columns.
type Cells = HashMap<(u64, u64), Vec<usize>>;

/// A paragraph, or a table with those of its cells.
enum Block {
    Paragraph(usize),
    Table(TableId, Cells),
}

/// A text as it is to be, paragraph by paragraph.
struct NewText<'p> {
    paragraphs: Vec<(BlockId, &'p Paragraph)>,
    /// The elements of the paragraphs, until each has found its place. One
    /// that the file has nothing for has none.
    woven: Vec<Option<Woven>>,
    /// The comments whose marks go, or are made anew.
    gone: HashSet<String>,
}

impl<'p> Patch<'p, '_> {
    /// Makes the file say what the document does; tells whether there was
    /// anything to do.
    fn run(&mut self) -> Result<bool, DocxError> {
        let mut is_changed = self.properties()?;
        is_changed |= self.theme()?;
        is_changed |= self.styles()?;
        is_changed |= self.lists()?;
        self.shared.last_drawing = self.base.last_drawing();
        // The headers and footers first, which the sections in the body
        // name.
        let is_page_text = |text: &&BaseText<'_>| !text.is_comment;
        for text in self.base.texts.iter().skip(1).filter(is_page_text) {
            is_changed |= self.text(text)?;
        }
        for (story, kind) in self.now.stories() {
            let edge = match kind {
                StoryKind::Header => PageEdge::Header,
                StoryKind::Footer => PageEdge::Footer,
                _ => continue,
            };
            let is_known = self.base.texts.iter().any(|text| text.story == Some(story));
            if !is_known && self.is_shown(story) {
                self.new_text(story, edge)?;
                is_changed = true;
            }
        }
        is_changed |= self.comments()?;
        for text in self.base.texts.iter().take(1) {
            is_changed |= self.text(text)?;
        }
        if is_changed {
            self.paper_design()?;
            self.notes()?;
            self.shared.added.put(
                &mut self.shared.editor,
                &self.shared.main,
                &self.shared.added_ids,
                self.shared.strict,
            )?;
        }
        Ok(is_changed)
    }

    /// Whether a section shows a header or footer.
    fn is_shown(&self, story: StoryId) -> bool {
        let spans = self.now.section_spans();
        let mut sections = spans.iter().filter_map(|span| self.now.section(span.id));
        sections.any(|section| base::shown(section).any(|(_, _, shown)| shown == story))
    }

    /// The document's own properties, and what holds for all of its pages.
    fn properties(&mut self) -> Result<bool, DocxError> {
        let was = &self.base.read.document;
        let (old, new) = (was.meta(), self.now.meta());
        let fields = [
            ("dc:title", &old.title, &new.title),
            ("dc:subject", &old.subject, &new.subject),
            ("dc:creator", &old.author, &new.author),
            ("cp:keywords", &old.keywords, &new.keywords),
            ("dc:description", &old.description, &new.description),
        ];
        let changes: Vec<(&str, Option<&str>)> = (fields.iter())
            .filter(|(_, old, new)| old != new)
            .map(|(name, _, new)| (*name, new.as_deref()))
            .collect();
        self.shared.editor.set_core_properties(&changes)?;
        let (old, new) = (was.settings(), self.now.settings());
        let is_other = old != new;
        if is_other {
            self.settings(old, new)?;
        }
        Ok(is_other || !changes.is_empty())
    }

    /// The theme, which a file that has none is given once something in the
    /// document follows it.
    fn theme(&mut self) -> Result<bool, DocxError> {
        let (was, now) = (self.base.read.document.theme(), self.now.theme());
        let main = &self.base.read.main;
        let editor = &mut self.shared.editor;
        let part = editor.related(main, "/theme")?;
        let part = part.filter(|part| editor.has_part(part));
        let Some(part) = part.as_ref().filter(|_| self.base.read.has_theme) else {
            if !theme::is_needed(self.now) {
                return Ok(false);
            }
            let mut markup = theme::part(self.now);
            if self.shared.strict {
                markup = markup.replace(NS_A, "http://purl.oclc.org/ooxml/drawingml/main");
            }
            let markup = markup.into_bytes();
            // One that cannot be read did nothing.
            if let Some(part) = part {
                editor.put(&part, markup)?;
                return Ok(true);
            }
            editor.unrelate(main, |rel| rel.kind.ends_with("/theme"))?;
            let part = editor.add("word/theme/theme1.xml", theme::CONTENT_TYPE, markup)?;
            let kind = self.shared.kind(REL_THEME);
            self.shared.editor.relate(main, &kind, &part, false)?;
            return Ok(true);
        };
        if was == now {
            return Ok(false);
        }
        let Some(mut tree) = editor.tree(part, &[])? else {
            return Ok(false);
        };
        kernova_ooxml::theme::change(
            &mut tree.root,
            (&was.colors, &was.fonts),
            (&now.name, &now.colors, &now.fonts),
        );
        editor.put_tree(part, &tree)?;
        Ok(true)
    }

    /// Changes the body, or a header or footer.
    fn text(&mut self, text: &BaseText<'_>) -> Result<bool, DocxError> {
        let was = Refs::of(text.root);
        self.refs.0.extend(was.clone());
        // One that is no longer in the document goes with what names it.
        let Some(story) = text.story else {
            return Ok(true);
        };
        let is_body = story == StoryId::BODY;
        let always = is_body && self.has_new_sections();
        let Some(mut new) = self.woven(text, story, always)? else {
            self.refs.1.extend(was);
            return Ok(false);
        };
        if is_body {
            self.sections(text, &mut new)?;
        }
        let blocks = new.blocks();
        let mut root = text.root.clone();
        let own = match is_body {
            true => root.child_mut("w:body"),
            false => Some(&mut root),
        };
        if let Some(own) = own {
            let items = self.holder(text, own, blocks, &mut new)?;
            *own.items_mut() = items;
            if is_body {
                self.last_section(own)?;
            }
        }
        if !new.gone.is_empty() || is_body && !self.threads.is_empty() {
            ranges::clean(&mut root, &new.gone);
        }
        changes::finish_changes(&mut root, text.root, &mut self.moves);
        if is_body {
            crate::groups::join(&mut root);
        }
        let now = Refs::of(&root);
        let mut tree = (*self.base.read.trace.texts[text.index].tree).clone();
        tree.root = root;
        self.shared.editor.put_tree(text.part, &tree)?;
        self.drop_unnamed(text.part, &was, &now)?;
        self.refs.1.extend(now);
        Ok(true)
    }

    /// Writes a header or footer that is not from the file.
    fn new_text(&mut self, story: StoryId, edge: PageEdge) -> Result<(), DocxError> {
        let (name, like, kind, content) = match edge {
            PageEdge::Header => ("w:hdr", "word/header1.xml", REL_HEADER, "header"),
            PageEdge::Footer => ("w:ftr", "word/footer1.xml", REL_FOOTER, "footer"),
        };
        let content =
            format!("application/vnd.openxmlformats-officedocument.wordprocessingml.{content}+xml");
        let part = self.shared.editor.add(like, &content, Vec::new())?;
        let scope = match self.shared.strict {
            true => self.base.texts[0].root.scope().clone(),
            false => Scope::of(&["w", "r", "wp", "a", "pic"]),
        };
        let mut root = Elem::new(&scope, name);
        let holder = root.clone();
        let text = BaseText::empty(&part, &holder);
        let Some(mut new) = self.woven(&text, story, true)? else {
            return Ok(());
        };
        let blocks = new.blocks();
        let items = self.holder(&text, &holder, blocks, &mut new)?;
        root.items_mut().extend(items);
        changes::finish_changes(&mut root, &holder, &mut self.moves);
        self.shared.editor.put_tree(&part, &Tree::new(root))?;
        let kind = self.shared.kind(kind);
        let main = &self.base.read.main;
        self.shared.editor.relate(main, &kind, &part, false)?;
        self.texts.insert(story, part);
        Ok(())
    }

    /// The paragraphs of a text as they are to be; `None` if they and its
    /// tables are as they were, unless the file has nothing yet for it.
    fn woven(
        &mut self,
        text: &BaseText<'_>,
        story: StoryId,
        always: bool,
    ) -> Result<Option<NewText<'p>>, DocxError> {
        let blocks = self.now.story(story).unwrap_or_default();
        let paragraphs: Vec<_> = names::paragraphs(blocks).collect();
        let last = paragraphs.len().checked_sub(1);
        // What was put into a cell that the file has not is there only as
        // long as it is alone.
        let is_alone = |n: usize| {
            let cell = |n: usize| paragraphs.get(n).and_then(|(_, paragraph)| paragraph.cell);
            let is_other = |other: Option<usize>| other.and_then(cell) != cell(n);
            cell(n).is_none() || is_other(n.checked_sub(1)) && is_other(Some(n + 1))
        };
        let there: Vec<usize> = (paragraphs.iter().enumerate())
            .filter(|(n, (id, paragraph))| {
                !is_alone(*n) || !self.base.is_added(*id, paragraph, Some(*n) == last)
            })
            .map(|(n, _)| n)
            .collect();
        let has_same_tables = text
            .tables
            .iter()
            .all(|t| self.now.table(t.id) == Some(&t.def))
            && there.len() == text.order.len()
            && (there.iter().zip(&text.order))
                .all(|(n, b)| paragraphs[*n].1.cell == text.paragraphs[*b].paragraph.cell);
        let ids = self.ids.clone();
        let now = there.iter().map(|n| paragraphs[*n]).collect();
        let mut weaver = Weaver::new(self.base, text, now, &ids);
        if story == StoryId::BODY {
            weaver.mark_comments(&self.threads);
        }
        let has_same_marks = weaver.marks.before.is_empty() && weaver.marks.gone.is_empty();
        if weaver.is_same() && has_same_tables && has_same_marks && !always {
            return Ok(None);
        }
        let mut out = Out {
            shared: &mut self.shared,
            part: text.part.to_owned(),
            now: self.now,
            pictures: &self.pictures,
        };
        let mut woven: Vec<Option<Woven>> = paragraphs.iter().map(|_| None).collect();
        for (n, paragraph) in there.into_iter().zip(weaver.weave(&mut out)?) {
            woven[n] = Some(paragraph);
        }
        let gone = std::mem::take(&mut weaver.marks.gone);
        Ok(Some(NewText {
            paragraphs,
            woven,
            gone,
        }))
    }

    /// What an element that holds paragraphs and tables holds now.
    fn holder(
        &mut self,
        text: &BaseText<'_>,
        holder: &Elem,
        blocks: Vec<Block>,
        new: &mut NewText<'_>,
    ) -> Result<Vec<Item>, DocxError> {
        let mut nodes = Vec::with_capacity(blocks.len());
        for block in blocks {
            match block {
                Block::Paragraph(n) => {
                    if let Some(woven) = new.woven[n].take() {
                        nodes.push(Node {
                            was: woven.was.map(|b| weave::start(text.paragraphs[b].elem)),
                            elem: woven.elem,
                            is_same: woven.is_same,
                        });
                    }
                }
                Block::Table(id, cells) => nodes.push(self.table(text, id, &cells, new)?),
            }
        }
        let mut places = text.starts.clone();
        places.extend(text.tables.iter().map(|table| weave::start(table.elem)));
        Ok(arrange(holder, &|place| places.contains(&place), nodes))
    }
}

impl NewText<'_> {
    /// The paragraphs, those of tables put together.
    fn blocks(&self) -> Vec<Block> {
        let mut blocks: Vec<Block> = Vec::new();
        for (n, (_, paragraph)) in self.paragraphs.iter().enumerate() {
            let is_there = self.woven[n].is_some();
            let Some(cell) = paragraph.cell else {
                if is_there {
                    blocks.push(Block::Paragraph(n));
                }
                continue;
            };
            let is_open = |block: &Block| matches!(block, Block::Table(id, _) if *id == cell.table);
            if !blocks.last().is_some_and(is_open) {
                blocks.push(Block::Table(cell.table, HashMap::new()));
            }
            if let Some(Block::Table(_, cells)) = blocks.last_mut().filter(|_| is_there) {
                cells.entry((cell.row, cell.column)).or_default().push(n);
            }
        }
        blocks
    }
}
