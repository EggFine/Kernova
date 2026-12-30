//! Resolve local drops in place. Clipboard bytes and external files are
//! copied beside the document; never follow an assets directory symlink.
use super::*;
use std::{
    fs,
    io::{self, Write},
    path::Path,
};

#[derive(Clone)]
pub(in crate::workspace) enum Pictures {
    Files(Vec<PathBuf>),
    Clipboard(Arc<[u8]>),
}

fn store(folder: &Path, bytes: &[u8]) -> io::Result<PathBuf> {
    let ext = kernova_document::ImageFormat::sniff(bytes)
        .ok_or_else(|| io::Error::other("无法识别图片格式"))?
        .extension();
    let folder = folder.canonicalize()?;
    let dir = folder.join("assets");
    if let Err(e) = fs::create_dir(&dir)
        && e.kind() != io::ErrorKind::AlreadyExists
    {
        return Err(e);
    }
    let meta = fs::symlink_metadata(&dir)?;
    if !meta.is_dir() || meta.is_symlink() || dir.canonicalize()? != dir {
        return Err(io::Error::other("附件目录必须是文档旁的本地文件夹"));
    }
    let mut file = tempfile::Builder::new()
        .prefix("image-")
        .suffix(&format!(".{ext}"))
        .tempfile_in(&dir)?;
    file.write_all(bytes)?;
    file.flush()?;
    let (_, path) = file.keep().map_err(|err| err.error)?;
    Ok(path)
}

fn relative(folder: &Path, path: &Path) -> io::Result<String> {
    let path = path
        .strip_prefix(folder)
        .map_err(|_| io::Error::other("附件不在文档目录内"))?;
    Ok(path
        .to_string_lossy()
        .replace('\\', "/")
        .replace('%', "%25")
        .replace(' ', "%20")
        .replace('#', "%23")
        .replace('?', "%3F")
        .replace(')', "%29")
        .replace('(', "%28"))
}

fn prepare(folder: &Path, pictures: Pictures) -> io::Result<Vec<(String, String)>> {
    let folder = folder.canonicalize()?;
    match pictures {
        Pictures::Clipboard(bytes) => {
            let path = store(&folder, &bytes)?;
            Ok(vec![("图片".into(), relative(&folder, &path)?)])
        }
        Pictures::Files(paths) => paths
            .into_iter()
            .map(|path| {
                let path = path.canonicalize()?;
                let label = path
                    .file_stem()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .replace('\\', "\\\\")
                    .replace('[', "\\[")
                    .replace(']', "\\]");
                let target = if path.starts_with(&folder) {
                    path
                } else {
                    store(&folder, &fs::read(path)?)?
                };
                Ok((label, relative(&folder, &target)?))
            })
            .collect(),
    }
}

impl Workspace {
    pub(super) fn paste_picture(&mut self, w: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(item) = cx.read_from_clipboard() else {
            return false;
        };
        for entry in item.into_entries() {
            let pictures = match entry {
                ClipboardEntry::Image(image) => Pictures::Clipboard(image.bytes.into()),
                ClipboardEntry::ExternalPaths(files)
                    if files.paths().iter().all(|p| {
                        p.extension()
                            .and_then(|e| e.to_str())
                            .and_then(kernova_document::ImageFormat::from_extension)
                            .is_some()
                    }) =>
                {
                    Pictures::Files(files.paths().to_vec())
                }
                _ => continue,
            };
            self.attach_pictures(pictures, w, cx);
            return true;
        }
        false
    }

    pub(in crate::workspace) fn picture_links(
        &mut self,
        paths: &[PathBuf],
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.attach_pictures(Pictures::Files(paths.to_vec()), w, cx);
    }

    pub(in crate::workspace) fn attach_pictures(
        &mut self,
        pictures: Pictures,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(md) = &self.markdown else {
            return;
        };
        let Some(folder) = self
            .file
            .as_ref()
            .and_then(|file| file.path.parent())
            .map(PathBuf::from)
        else {
            self.save(Some(super::super::AfterSave::Pictures(pictures)), w, cx);
            return;
        };
        let owner = md.input.entity_id();
        let revision = md.revision;
        let at = md.input.read(cx).selected_range();
        // A trailing HTML comment owns the rest of its Markdown line.
        let text = md.input.read(cx).text();
        let row = text.offset_to_point(at.start).row;
        let new_block = at.is_empty()
            && text
                .slice(text.line_start_offset(row)..at.start)
                .to_string()
                .trim_start()
                .starts_with("<!--");
        let original = panel::link_range(md, cx, true)
            .filter(|r| *r == at)
            .map(|r| text.slice(r).to_string());
        let task = cx.background_spawn(async move { prepare(&folder, pictures) });
        cx.spawn_in(w, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, w, cx| {
                let Some(md) = this
                    .markdown
                    .as_ref()
                    .filter(|md| md.input.entity_id() == owner)
                else {
                    return;
                };
                let items = match result {
                    Ok(items) => items,
                    Err(err) => {
                        this.notify(
                            neo_ui::Toast::warning(format!("无法添加图片。{err}")),
                            w,
                            cx,
                        );
                        return;
                    }
                };
                if md.revision != revision {
                    this.notify(
                        neo_ui::Toast::warning("正文已变化，未插入图片。请在目标位置重试。"),
                        w,
                        cx,
                    );
                    return;
                }
                let links = items
                    .into_iter()
                    .enumerate()
                    .map(|(i, (title, url))| {
                        if i == 0
                            && let Some(old) = original.as_deref().and_then(panel::link_parts)
                        {
                            format!("![{}]({url}{})", old.label, old.suffix)
                        } else {
                            format!("![{title}]({url})")
                        }
                    })
                    .collect::<Vec<_>>();
                let mut value = links.join("\n\n");
                if new_block {
                    value.insert_str(0, "\n\n");
                }
                md.replace(Change::wrap(at, &value, "", ""), w, cx);
                if md.mode(w) == Mode::Preview {
                    this.change_mode(Mode::Source, w, cx);
                } else {
                    md.focus(w, cx);
                }
            });
        })
        .detach();
    }
}
