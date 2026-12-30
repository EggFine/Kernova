//! Copies of unsaved documents, workbooks and presentations kept for after
//! a crash.
//!
//! Each window holds a session in the recovery directory: a lock file it
//! keeps locked while it runs, and, while its file has unsaved changes, a
//! copy of it in Kernova's own format (`.knd`, `.kns` or `.knp`) and a
//! `.json` note of where it came from. A window that closes normally
//! removes them. Copies whose lock nobody holds belong to a Kernova that
//! ended without closing its window; the next Kernova offers them back,
//! each in a window of its kind.

use kernova_document::Document;
use kernova_format::Format;
use kernova_format::presentation::PresentationFormat;
use kernova_format::workbook::WorkbookFormat;
use kernova_sheet::Workbook;
use kernova_slides::Presentation;
use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

/// What a copy is of, which says the window it goes back to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CopyKind {
    /// Copies from before workbooks and presentations had them are
    /// documents.
    #[default]
    Document,
    Markdown,
    Text,
    Workbook,
    Presentation,
}

impl CopyKind {
    const ALL: [CopyKind; 5] = [
        CopyKind::Text,
        CopyKind::Markdown,
        CopyKind::Document,
        CopyKind::Workbook,
        CopyKind::Presentation,
    ];

    fn extension(self) -> &'static str {
        match self {
            CopyKind::Document => "knd",
            CopyKind::Markdown => "md",
            CopyKind::Text => "txt",
            CopyKind::Workbook => "kns",
            CopyKind::Presentation => "knp",
        }
    }
}

/// Where a recovered document came from.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct RecoveryInfo {
    pub kind: CopyKind,
    /// The name the window showed for the document.
    pub name: String,
    /// The file the document was opened from or last saved to.
    pub file: Option<PathBuf>,
    /// What could not be imported from that file.
    pub dropped: Vec<String>,
    /// When the copy was written, in seconds since 1970.
    pub saved_at: u64,
}

/// The directory that holds the recovery copies.
#[derive(Clone, Debug)]
pub struct RecoveryDir(PathBuf);

impl RecoveryDir {
    /// The directory for the current user, if the system says where that
    /// user's application data goes.
    pub fn for_user() -> Option<Self> {
        Some(RecoveryDir(crate::state::data_dir()?.join("recovery")))
    }

    #[cfg(test)]
    pub fn at(path: PathBuf) -> Self {
        RecoveryDir(path)
    }

    /// Starts a session for a window, holding its lock.
    pub fn start_session(&self) -> io::Result<RecoverySession> {
        fs::create_dir_all(&self.0)?;
        let id = new_id();
        let lock = File::create(self.path(&id, "lock"))?;
        lock.try_lock().map_err(io::Error::other)?;
        Ok(RecoverySession {
            dir: self.clone(),
            id,
            lock: Some(lock),
        })
    }

    /// The copies left by Kernovas that ended without closing their windows,
    /// newest first. Each holds its lock, so no other window takes it too.
    pub fn orphans(&self) -> Vec<Orphan> {
        let Ok(entries) = fs::read_dir(&self.0) else {
            return Vec::new();
        };
        let mut orphans = Vec::new();
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().is_none_or(|extension| extension != "lock") {
                continue;
            }
            let Some(id) = path
                .file_stem()
                .map(|stem| stem.to_string_lossy().into_owned())
            else {
                continue;
            };
            let Ok(lock) = File::options().write(true).open(&path) else {
                continue;
            };
            if lock.try_lock().is_err() {
                // Its window is still open.
                continue;
            }
            let info = fs::read(self.path(&id, "json"))
                .ok()
                .and_then(|bytes| serde_json::from_slice::<RecoveryInfo>(&bytes).ok());
            match info {
                Some(info) if self.path(&id, info.kind.extension()).is_file() => {
                    orphans.push(Orphan {
                        dir: self.clone(),
                        id,
                        info,
                        lock: Some(lock),
                    })
                }
                // A session that never had unsaved changes left only its lock.
                _ => {
                    drop(lock);
                    remove_files(self, &id);
                }
            }
        }
        orphans.sort_by_key(|orphan| std::cmp::Reverse(orphan.info.saved_at));
        orphans
    }

    fn path(&self, id: &str, extension: &str) -> PathBuf {
        self.0.join(format!("{id}.{extension}"))
    }
}

/// A window's session: where its copy goes.
pub struct RecoverySession {
    dir: RecoveryDir,
    id: String,
    /// `None` once the session ended.
    lock: Option<File>,
}

impl RecoverySession {
    /// Writes a copy of the document, replacing the last one.
    pub fn save(&self, doc: &Document, info: &RecoveryInfo) -> io::Result<()> {
        kernova_format::save_copy(
            &self.dir.path(&self.id, CopyKind::Document.extension()),
            doc,
        )
        .map_err(io::Error::other)?;
        self.note(&RecoveryInfo {
            kind: CopyKind::Document,
            ..info.clone()
        })
    }

    /// Keep the editable syntax, even for an untitled Markdown buffer.
    pub fn save_text(&self, source: &str, info: &RecoveryInfo) -> io::Result<()> {
        kernova_format::save_source_bytes(
            &self.dir.path(&self.id, CopyKind::Text.extension()),
            source.as_bytes(),
        )
        .map_err(io::Error::other)?;
        self.note(&RecoveryInfo {
            kind: CopyKind::Text,
            ..info.clone()
        })
    }
    pub fn save_markdown(&self, source: &str, info: &RecoveryInfo) -> io::Result<()> {
        kernova_format::save_markdown_source(
            &self.dir.path(&self.id, CopyKind::Markdown.extension()),
            source,
        )
        .map_err(io::Error::other)?;
        self.note(&RecoveryInfo {
            kind: CopyKind::Markdown,
            ..info.clone()
        })
    }

    /// Writes a copy of a workbook, replacing the last one.
    pub fn save_workbook(&self, workbook: &Workbook, info: &RecoveryInfo) -> io::Result<()> {
        kernova_format::workbook::save_copy(
            &self.dir.path(&self.id, CopyKind::Workbook.extension()),
            workbook,
        )
        .map_err(io::Error::other)?;
        self.note(&RecoveryInfo {
            kind: CopyKind::Workbook,
            ..info.clone()
        })
    }

    /// Writes a copy of a presentation, replacing the last one.
    pub fn save_presentation(
        &self,
        presentation: &Presentation,
        info: &RecoveryInfo,
    ) -> io::Result<()> {
        kernova_format::presentation::save_copy(
            &self.dir.path(&self.id, CopyKind::Presentation.extension()),
            presentation,
        )
        .map_err(io::Error::other)?;
        self.note(&RecoveryInfo {
            kind: CopyKind::Presentation,
            ..info.clone()
        })
    }

    /// Writes the note beside a copy just written.
    fn note(&self, info: &RecoveryInfo) -> io::Result<()> {
        let note = serde_json::to_vec_pretty(info).map_err(io::Error::other)?;
        let path = self.dir.path(&self.id, "json");
        let temp = self.dir.path(&self.id, "json.tmp");
        fs::write(&temp, note)?;
        fs::rename(temp, path)
    }

    /// Removes the copy, as when the document is saved.
    pub fn clear(&self) {
        for kind in CopyKind::ALL {
            let _ = fs::remove_file(self.dir.path(&self.id, kind.extension()));
        }
        let _ = fs::remove_file(self.dir.path(&self.id, "json"));
    }

    /// Takes over an orphan's copy, as when its document is recovered into
    /// this session's window, so it stays safe until the next copy.
    pub fn adopt(&self, orphan: Orphan) -> io::Result<()> {
        for extension in [orphan.info.kind.extension(), "json"] {
            fs::rename(
                orphan.dir.path(&orphan.id, extension),
                self.dir.path(&self.id, extension),
            )?;
        }
        orphan.discard();
        Ok(())
    }

    /// Ends the session as a crash would, leaving its copy behind.
    #[cfg(test)]
    fn abandon(mut self) {
        self.lock = None;
    }
}

impl Drop for RecoverySession {
    /// A window that closes removes its session.
    fn drop(&mut self) {
        if let Some(lock) = self.lock.take() {
            drop(lock);
            remove_files(&self.dir, &self.id);
        }
    }
}

/// A copy left by a Kernova that ended without closing its window.
pub struct Orphan {
    dir: RecoveryDir,
    id: String,
    info: RecoveryInfo,
    lock: Option<File>,
}

impl Orphan {
    pub fn info(&self) -> &RecoveryInfo {
        &self.info
    }

    pub fn load_text(&self) -> io::Result<String> {
        fs::read_to_string(self.dir.path(&self.id, CopyKind::Text.extension()))
    }
    pub fn load_markdown(&self) -> io::Result<String> {
        fs::read_to_string(self.dir.path(&self.id, CopyKind::Markdown.extension()))
    }

    /// The document as it was last copied.
    pub fn load(&self) -> Result<Document, kernova_format::FormatError> {
        let bytes = fs::read(self.dir.path(&self.id, "knd"))?;
        Ok(kernova_format::import(Format::Native, &bytes)?.document)
    }

    /// The workbook as it was last copied.
    pub fn load_workbook(&self) -> Result<Workbook, kernova_format::FormatError> {
        let bytes = fs::read(self.dir.path(&self.id, CopyKind::Workbook.extension()))?;
        Ok(kernova_format::workbook::import(WorkbookFormat::Native, &bytes, "")?.workbook)
    }

    /// The presentation as it was last copied.
    pub fn load_presentation(&self) -> Result<Presentation, kernova_format::FormatError> {
        let bytes = fs::read(self.dir.path(&self.id, CopyKind::Presentation.extension()))?;
        Ok(kernova_format::presentation::import(PresentationFormat::Native, &bytes)?.presentation)
    }

    /// Removes the copy, as when the person chose not to recover it.
    pub fn discard(mut self) {
        drop(self.lock.take());
        remove_files(&self.dir, &self.id);
    }
}

fn remove_files(dir: &RecoveryDir, id: &str) {
    for extension in ["knd", "md", "kns", "knp", "json", "lock"] {
        let _ = fs::remove_file(dir.path(id, extension));
    }
}

/// A workbook's or a presentation's window's copies: its session, and the
/// version of its file last copied, to copy again only after a change.
/// `V` is whatever names a version: a number, or a history's revision.
pub struct Autosave<V = u64> {
    dir: RecoveryDir,
    session: Arc<RecoverySession>,
    /// The version last copied, and whether it was unsaved then; nothing
    /// before the first copy.
    copied: Option<(V, bool)>,
}

impl<V: Copy + PartialEq> Autosave<V> {
    /// A session in `dir`, if there is one and it can be started.
    pub fn start(dir: Option<RecoveryDir>) -> Option<Self> {
        let dir = dir?;
        let session = dir.start_session().ok()?;
        Some(Autosave {
            dir,
            session: Arc::new(session),
            copied: None,
        })
    }

    /// Whether the file changed since the last copy, or was saved since:
    /// its version, and whether it has unsaved changes. It counts as
    /// copied now.
    pub fn changed(&mut self, version: V, modified: bool) -> bool {
        let now = (version, modified);
        match self.copied.replace(now) {
            Some(before) => before != now,
            // Nothing copied yet: only unsaved changes need a copy.
            None => modified,
        }
    }

    pub fn session(&self) -> Arc<RecoverySession> {
        self.session.clone()
    }

    /// The copies left by Kernovas that ended without closing a window.
    pub fn orphans(&self) -> Vec<Orphan> {
        self.dir.orphans()
    }

    /// Takes over a recovered copy, which then stays safe until the next
    /// one: the version shown now counts as copied.
    pub fn adopt(&mut self, orphan: Orphan, version: V) {
        self.copied = Some((version, true));
        if let Err(error) = self.session.adopt(orphan) {
            log::warn!("could not keep the recovered copy: {error}");
        }
    }

    /// Ends the session as a crash would, leaving its copy behind.
    #[cfg(test)]
    pub fn abandon(self) {
        if let Ok(session) = Arc::try_unwrap(self.session) {
            session.abandon();
        }
    }
}

/// The question that offers the copies back: its title and its lines.
pub fn question(orphans: &[Orphan]) -> (String, Vec<String>) {
    let noun = if orphans
        .iter()
        .all(|orphan| orphan.info.kind == CopyKind::Document)
    {
        "文档"
    } else {
        "文件"
    };
    let mut detail = vec![format!("找到 {} 份没有保存的{noun}：", orphans.len())];
    detail.extend(orphans.iter().map(|orphan| {
        format!(
            "{}（{}自动保存）",
            orphan.info.name,
            age(orphan.info.saved_at)
        )
    }));
    detail.push("恢复后请记得保存。放弃后这些内容将无法找回。".into());
    ("Kernova 上次没有正常关闭".into(), detail)
}

/// Opens a recovered copy in a new window of its kind.
pub fn open_in_new_window(orphan: Orphan, cx: &mut gpui_kit::App) {
    use gpui_kit::*;
    match orphan.info.kind {
        CopyKind::Markdown | CopyKind::Text | CopyKind::Document => {
            let opening = crate::workspace::open_window(cx);
            cx.spawn(async move |cx| {
                let (handle, workspace) = opening.await?;
                handle.update(cx, |_, window, cx| {
                    workspace.update(cx, |workspace, cx| {
                        workspace.recover_one(orphan, window, cx)
                    })
                })
            })
            .detach_and_log_err(cx);
        }
        CopyKind::Workbook => {
            let opening = crate::workbook::open_window(cx);
            cx.spawn(async move |cx| {
                let (handle, book) = opening.await?;
                handle.update(cx, |_, window, cx| {
                    book.update(cx, |book, cx| book.recover_one(orphan, window, cx))
                })
            })
            .detach_and_log_err(cx);
        }
        CopyKind::Presentation => {
            let opening = crate::slides::open_window(cx);
            cx.spawn(async move |cx| {
                let (handle, shown) = opening.await?;
                handle.update(cx, |_, window, cx| {
                    shown.update(cx, |shown, cx| shown.recover_one(orphan, window, cx))
                })
            })
            .detach_and_log_err(cx);
        }
    }
}

/// An id no other session has: the process and a counter, with the time to
/// set apart a later process that gets the same number.
fn new_id() -> String {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_nanos());
    format!(
        "{}-{nanos:x}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    )
}

/// Seconds since 1970, for [`RecoveryInfo::saved_at`].
pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

/// How long ago a copy was written, as a person would say it.
pub fn age(saved_at: u64) -> String {
    let minutes = now().saturating_sub(saved_at) / 60;
    match minutes {
        0 => "刚刚".into(),
        1..60 => format!("{minutes} 分钟前"),
        60..1440 => format!("{} 小时前", minutes / 60),
        _ => format!("{} 天前", minutes / 1440),
    }
}

#[cfg(test)]
pub(crate) fn abandoned_copy(path: &std::path::Path, kind: CopyKind) -> Orphan {
    let dir = RecoveryDir::at(path.parent().unwrap().join("orphan"));
    let saver = dir.start_session().unwrap();
    let info = RecoveryInfo {
        kind,
        name: "repro".into(),
        file: Some(path.to_owned()),
        saved_at: now(),
        dropped: vec![],
    };
    match kind {
        CopyKind::Document => {
            let mut b = Document::builder();
            b.push(kernova_document::Paragraph::with_text("draft"));
            saver.save(&b.build(), &info).unwrap()
        }
        CopyKind::Markdown => saver.save_markdown("# draft\n", &info).unwrap(),
        CopyKind::Workbook => saver.save_workbook(&Workbook::new(), &info).unwrap(),
        CopyKind::Presentation => saver
            .save_presentation(&Presentation::new(), &info)
            .unwrap(),
        _ => panic!(),
    }
    saver.abandon();
    dir.orphans().pop().unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;
    use kernova_document::{Origin, Paragraph};

    fn temp_dir(tag: &str) -> RecoveryDir {
        let path =
            std::env::temp_dir().join(format!("kernova-recovery-{}-{tag}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        RecoveryDir::at(path)
    }

    fn doc(text: &str) -> Document {
        let mut doc = Document::new();
        doc.edit(Origin::User, |tx| {
            tx.insert_paragraphs(None, vec![Paragraph::with_text(text)])
        })
        .unwrap();
        doc
    }

    fn info(name: &str) -> RecoveryInfo {
        RecoveryInfo {
            kind: CopyKind::Document,
            name: name.into(),
            file: Some(PathBuf::from("报告.docx")),
            dropped: vec!["表格已转换为普通段落。".into()],
            saved_at: now(),
        }
    }

    #[test]
    fn a_crashed_session_leaves_its_copy_for_the_next_kernova() {
        let dir = temp_dir("crash");
        let session = dir.start_session().unwrap();
        session
            .save(&doc("没保存的内容"), &info("报告.docx"))
            .unwrap();
        // While the window runs, its copy is nobody else's.
        assert!(dir.orphans().is_empty());

        session.abandon();
        let orphans = dir.orphans();
        assert_eq!(orphans.len(), 1);
        assert_eq!(
            orphans[0].info(),
            &info("报告.docx").clone_with_time(orphans[0].info().saved_at)
        );
        assert!(
            orphans[0]
                .load()
                .unwrap()
                .plain_text()
                .contains("没保存的内容")
        );
        // A second Kernova starting meanwhile does not see it.
        assert!(dir.orphans().is_empty());

        let next = dir.start_session().unwrap();
        next.adopt(orphans.into_iter().next().unwrap()).unwrap();
        next.abandon();
        let again = dir.orphans();
        assert_eq!(again.len(), 1, "the adopted copy is the new session's");
        again.into_iter().for_each(Orphan::discard);
        assert!(dir.orphans().is_empty());
    }

    #[test]
    fn text_copy_keeps_its_metadata_across_adoption() {
        let dir = temp_dir("text-session");
        let source = r#"{"language":"Json","encoding":"Be","text":"中文"}"#;
        let session = dir.start_session().unwrap();
        session
            .save_text(
                source,
                &RecoveryInfo {
                    name: "未命名.json".into(),
                    ..Default::default()
                },
            )
            .unwrap();
        session.abandon();
        let copy = dir.orphans().pop().unwrap();
        assert_eq!(copy.info().kind, CopyKind::Text);
        assert_eq!(copy.load_text().unwrap(), source);
        let session = dir.start_session().unwrap();
        session.adopt(copy).unwrap();
        session.abandon();
        let copy = dir.orphans().pop().unwrap();
        assert_eq!(copy.load_text().unwrap(), source);
        copy.discard();
        assert!(dir.orphans().is_empty());
    }
    #[test]
    fn markdown_recovery_keeps_the_raw_buffer_even_when_untitled() {
        let dir = temp_dir("markdown");
        let source = "\u{feff}---\r\na: b\r\n---\r\n# 原稿\r\n<!-- 留下 -->";
        let session = dir.start_session().unwrap();
        session
            .save_markdown(
                source,
                &RecoveryInfo {
                    name: "未命名.md".into(),
                    ..Default::default()
                },
            )
            .unwrap();
        session.abandon();
        let copy = dir.orphans().pop().unwrap();
        assert_eq!(copy.info().kind, CopyKind::Markdown);
        assert!(copy.info().file.is_none());
        assert_eq!(copy.load_markdown().unwrap(), source);
        let next = dir.start_session().unwrap();
        next.adopt(copy).unwrap();
        next.abandon();
        let copy = dir.orphans().pop().unwrap();
        assert_eq!(copy.load_markdown().unwrap(), source);
        copy.discard();
        assert!(dir.orphans().is_empty());
    }

    #[test]
    fn closing_or_saving_removes_the_copy() {
        let dir = temp_dir("close");
        let session = dir.start_session().unwrap();
        session.save(&doc("内容"), &info("a.knd")).unwrap();
        session.clear();
        session.abandon();
        // Only a lock was left, and the scan removes it.
        assert!(dir.orphans().is_empty());
        assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 0);

        let session = dir.start_session().unwrap();
        session.save(&doc("内容"), &info("b.knd")).unwrap();
        drop(session);
        assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 0);
    }

    #[test]
    fn workbooks_and_presentations_come_back_as_what_they_were() {
        let dir = temp_dir("kinds");
        let mut presentation = Presentation::new();
        presentation
            .edit(kernova_slides::Origin::User, |tx| {
                tx.add_slide(0, kernova_slides::Layout::Title)?;
                tx.add_slide(1, kernova_slides::Layout::TitleAndContent)
            })
            .unwrap();
        let session = dir.start_session().unwrap();
        session
            .save_presentation(&presentation, &info("规划.pptx"))
            .unwrap();
        session.abandon();
        let mut workbook = Workbook::new();
        let sheet = workbook.sheets()[0].id();
        workbook
            .edit(kernova_sheet::Origin::User, |tx| {
                tx.set_input(sheet, "A1".parse().unwrap(), "苹果")
            })
            .unwrap();
        let session = dir.start_session().unwrap();
        session
            .save_workbook(&workbook, &info("报表.xlsx"))
            .unwrap();
        session.abandon();

        let orphans = dir.orphans();
        assert_eq!(orphans.len(), 2);
        let (title, detail) = question(&orphans);
        assert_eq!(title, "Kernova 上次没有正常关闭");
        assert_eq!(detail[0], "找到 2 份没有保存的文件：");
        for orphan in &orphans {
            match orphan.info().kind {
                CopyKind::Presentation => {
                    assert_eq!(orphan.load_presentation().unwrap().slides().len(), 2)
                }
                CopyKind::Workbook => {
                    let book = orphan.load_workbook().unwrap();
                    let first = book.sheets()[0].id();
                    assert_eq!(book.display(first, "A1".parse().unwrap()), "苹果");
                }
                CopyKind::Markdown | CopyKind::Text | CopyKind::Document => {
                    panic!("no document was copied")
                }
            }
        }
        // Taken over, a presentation's copy keeps its own kind.
        let next = dir.start_session().unwrap();
        let mut orphans = orphans.into_iter();
        next.adopt(orphans.next().unwrap()).unwrap();
        orphans.for_each(Orphan::discard);
        next.abandon();
        assert_eq!(dir.orphans().len(), 1);
        dir.orphans().into_iter().for_each(Orphan::discard);
        // A note from before kinds is a document's.
        let old: RecoveryInfo = serde_json::from_str(r#"{"name":"a.knd","savedAt":1}"#).unwrap();
        assert_eq!(old.kind, CopyKind::Document);
    }

    #[test]
    fn ages_read_naturally() {
        assert_eq!(age(now()), "刚刚");
        assert_eq!(age(now() - 5 * 60), "5 分钟前");
        assert_eq!(age(now() - 3 * 3600), "3 小时前");
        assert_eq!(age(now() - 2 * 86400), "2 天前");
    }

    impl RecoveryInfo {
        fn clone_with_time(mut self, saved_at: u64) -> Self {
            self.saved_at = saved_at;
            self
        }
    }
}
