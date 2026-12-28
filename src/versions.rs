//! Per-user saved versions. A previous file is copied verbatim, including
//! parts unknown to Kernova. A failed save drops the pending copy and never
//! evicts an older one. Recovery of unsaved drafts is separate.
use gpui_kit::{
    component::{WindowExt as _, v_flex},
    *,
};
use neo_ui::{Button, Dialog, DialogFooter};
use std::{
    fs::{self, File},
    hash::{DefaultHasher, Hash, Hasher},
    io::{self, Write},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

const KEEP: usize = 8;
const MAX_BYTES: u64 = 512 * 1024 * 1024;

#[derive(Clone)]
struct Previous {
    path: PathBuf,
    size: u64,
    when: SystemTime,
}

fn user_root() -> Option<PathBuf> {
    (!cfg!(test))
        .then(crate::state::data_dir)
        .flatten()
        .map(|d| d.join("versions"))
}

fn store(root: &Path, original: &Path) -> io::Result<PathBuf> {
    let path = fs::canonicalize(original)?;
    let mut key = DefaultHasher::new();
    path.hash(&mut key);
    let dir = root.join(format!("{:016x}", key.finish()));
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(&dir)?;
    if fs::symlink_metadata(&dir)?.file_type().is_symlink() {
        return Err(io::Error::other("版本目录不能是链接。"));
    }
    let identity = dir.join("origin");
    let bytes = path.as_os_str().as_encoded_bytes();
    match File::create_new(&identity) {
        Ok(mut file) => file.write_all(bytes)?,
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
            if fs::read(&identity)? != bytes {
                return Err(io::Error::other("版本目录与原文件不匹配。"));
            }
        }
        Err(e) => return Err(e),
    }
    Ok(dir)
}

fn list(dir: &Path) -> io::Result<Vec<Previous>> {
    let mut versions = vec![];
    for item in fs::read_dir(dir)? {
        let entry = item?;
        let path = entry.path();
        if path.extension().is_none_or(|ext| ext != "snapshot") || !entry.file_type()?.is_file() {
            continue;
        }
        let Some(when) = path
            .file_stem()
            .and_then(|v| v.to_str())
            .and_then(|v| v.parse::<u64>().ok())
        else {
            continue;
        };
        versions.push(Previous {
            path,
            when: UNIX_EPOCH + std::time::Duration::from_nanos(when),
            size: entry.metadata()?.len(),
        });
    }
    versions.sort_by_key(|v| std::cmp::Reverse(v.when));
    Ok(versions)
}

fn copy_new(src: &Path, dest: &Path) -> io::Result<()> {
    let mut input = File::open(src)?;
    let meta = input.metadata()?;
    if !meta.is_file() {
        return Err(io::Error::other("不是普通文件。"));
    }
    let mut output = File::create_new(dest)?;
    let result = (|| {
        let n = io::copy(&mut input, &mut output)?;
        output.sync_all()?;
        let end = input.metadata()?;
        if n != meta.len() || end.len() != n || meta.modified().ok() != end.modified().ok() {
            return Err(io::Error::other("复制期间文件已改变。"));
        }
        Ok(())
    })();
    drop(output);
    if result.is_err() {
        let _ = fs::remove_file(dest);
    }
    result
}

pub(crate) struct Pending {
    temporary: PathBuf,
    dir: PathBuf,
    _lock: File,
}

impl Pending {
    fn start(root: &Path, path: &Path) -> io::Result<Self> {
        if fs::metadata(path)?.len() > MAX_BYTES {
            return Err(io::Error::other("文件超过 512 MiB 的本地历史上限。"));
        }
        let dir = store(root, path)?;
        let lock = File::options()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(dir.join("lock"))?;
        lock.try_lock().map_err(io::Error::from)?;
        let temporary = dir.join("previous.tmp");
        if temporary.try_exists()? {
            fs::remove_file(&temporary)?;
        }
        copy_new(path, &temporary)?;
        Ok(Self {
            temporary,
            dir,
            _lock: lock,
        })
    }

    fn commit(self) -> io::Result<()> {
        let mut id = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let mut target = self.dir.join(format!("{id}.snapshot"));
        while target.try_exists()? {
            id += 1;
            target = self.dir.join(format!("{id}.snapshot"));
        }
        fs::rename(&self.temporary, target)?;
        let mut used = 0u64;
        for (n, version) in list(&self.dir)?.into_iter().enumerate() {
            used = used.saturating_add(version.size);
            if n >= KEEP || used > MAX_BYTES {
                fs::remove_file(version.path)?;
            }
        }
        Ok(())
    }
}
impl Drop for Pending {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.temporary);
    }
}

pub(crate) fn prepare(path: &Path) -> io::Result<Option<Pending>> {
    let Some(root) = user_root() else {
        return Ok(None);
    };
    if !path.try_exists()? || !path.is_file() {
        return Ok(None);
    }
    Pending::start(&root, path).map(Some)
}

pub(crate) fn finish(version: io::Result<Option<Pending>>) -> Option<String> {
    version
        .and_then(|pending| pending.map_or(Ok(()), Pending::commit))
        .err()
        .map(|e| format!("文件已保存，但本地版本历史未能完整更新。{e}"))
}

fn message(text: String, w: &mut Window, cx: &mut App) {
    Dialog::open(w, cx, move |d, _, _| {
        d.title("本地版本历史")
            .child(text.clone())
            .footer(DialogFooter::new().cancel("versions-close"))
    });
}

fn restore(original: &Path, previous: &Previous, w: &mut Window, cx: &mut App) {
    let mut suggested = PathBuf::from(original.file_stem().unwrap_or_default());
    suggested.as_mut_os_string().push("-已恢复");
    if let Some(ext) = original.extension() {
        suggested.as_mut_os_string().push(".");
        suggested.as_mut_os_string().push(ext);
    }
    let prompt = cx.prompt_for_new_path(
        original.parent().unwrap_or(Path::new(".")),
        suggested.to_str(),
    );
    let previous = previous.clone();
    let original = original.to_owned();
    w.spawn(cx, async move |cx| {
        let Ok(Ok(Some(mut dest))) = prompt.await else {
            return;
        };
        if dest.extension().is_none()
            && let Some(ext) = original.extension()
        {
            dest.set_extension(ext);
        }
        if dest.extension() != original.extension() {
            let _ = cx.update(|w, cx| message("恢复副本时请保留原文件的扩展名。".into(), w, cx));
            return;
        }
        let result = cx
            .background_spawn(async move { copy_new(&previous.path, &dest).map(|_| dest) })
            .await;
        let _ = cx.update(|w, cx| match result {
            Ok(path) => crate::workbook::open_file(path, cx),
            Err(e) => message(format!("恢复失败，请选择一个尚未使用的文件名。{e}"), w, cx),
        });
    })
    .detach();
}

pub(crate) fn show(path: PathBuf, w: &mut Window, cx: &mut App) {
    let Some(root) = user_root() else {
        return message("本地版本目录不可用。".into(), w, cx);
    };
    let file = path.clone();
    w.spawn(cx, async move |cx| {
        let result = cx
            .background_spawn(async move { list(&store(&root, &file)?) })
            .await;
        let _ = cx.update(|w, cx| {
            let versions = match result {
                Ok(v) if !v.is_empty() => v,
                Ok(_) => {
                    return message(
                        "尚无历史版本。在此文件上保存修改后，可在这里找回原来的版本。".into(),
                        w,
                        cx,
                    );
                }
                Err(e) => return message(format!("无法读取本地版本。{e}"), w, cx),
            };
            Dialog::open(w, cx, move |d, _, _| {
                let buttons = versions.iter().enumerate().map(|(i, v)| {
                    let version = v.clone();
                    let label = crate::start::modified_text(v.when)
                        .unwrap_or_else(|| format!("版本 {}", i + 1));
                    let path = path.clone();
                    Button::new(("restore-version", i))
                        .label(format!(
                            "{}　{} KiB　另存副本",
                            label,
                            v.size.div_ceil(1024)
                        ))
                        .on_click(move |_, w, cx| {
                            w.close_dialog(cx);
                            restore(&path, &version, w, cx);
                        })
                });
                d.title("本地版本历史")
                    .w(px(430.))
                    .child(
                        v_flex()
                            .gap(px(6.))
                            .child("保留最近 8 个版本，合计最多 512 MiB。恢复会创建新文件。")
                            .children(buttons),
                    )
                    .footer(DialogFooter::new().cancel("versions-close"))
            });
        });
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::{KEEP, Pending, SystemTime, UNIX_EPOCH, copy_new, fs, list, store};
    #[test]
    fn successful_overwrites_rotate_and_failed_saves_do_not() {
        let base = std::env::temp_dir().join(format!(
            "kernova-versions-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&base).unwrap();
        let doc = base.join("同名.docx");
        let root = base.join("history");
        for n in 0..KEEP + 3 {
            fs::write(&doc, n.to_string()).unwrap();
            Pending::start(&root, &doc).unwrap().commit().unwrap();
        }
        let pending = Pending::start(&root, &doc).unwrap();
        assert!(Pending::start(&root, &doc).is_err());
        drop(pending);
        let items = list(&store(&root, &doc).unwrap()).unwrap();
        assert_eq!(items.len(), KEEP);
        assert_eq!(fs::read_to_string(&items[KEEP - 1].path).unwrap(), "3");
        assert!(copy_new(&items[KEEP - 1].path, &doc).is_err());
        assert_eq!(fs::read_to_string(&doc).unwrap(), (KEEP + 2).to_string());
        let dest = base.join("已恢复.docx");
        copy_new(&items[0].path, &dest).unwrap();
        assert!(list(&store(&root, &dest).unwrap()).unwrap().is_empty());
        fs::remove_dir_all(&base).unwrap();
    }
}
