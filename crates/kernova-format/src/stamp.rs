//! Noticing that another program changed a file that is open here.

use std::fs::{self, File};
use std::hash::{DefaultHasher, Hasher};
use std::io::Read;
use std::path::Path;
use std::time::SystemTime;

/// What a file on disk was when it was opened or saved, to tell before
/// saving over it whether it still is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileStamp {
    size: u64,
    modified: Option<SystemTime>,
    content: u64,
}

impl FileStamp {
    /// The file as it is now; `None` if it cannot be read.
    pub fn of(path: &Path) -> Option<FileStamp> {
        // The time first: a change after this shows as one.
        let about = fs::metadata(path).ok()?;
        Some(FileStamp {
            size: about.len(),
            modified: about.modified().ok(),
            content: content_of(path)?,
        })
    }

    /// Whether the file holds something else now. A file that was only
    /// touched, or that is gone, does not: saving loses nothing then.
    pub fn is_outdated(&self, path: &Path) -> bool {
        let Ok(about) = fs::metadata(path) else {
            return false;
        };
        if about.len() != self.size {
            return true;
        }
        if self.modified.is_some() && about.modified().ok() == self.modified {
            return false;
        }
        content_of(path).is_some_and(|content| content != self.content)
    }
}

fn content_of(path: &Path) -> Option<u64> {
    let mut file = File::open(path).ok()?;
    let mut hasher = DefaultHasher::new();
    let mut chunk = vec![0; 64 * 1024];
    loop {
        match file.read(&mut chunk).ok()? {
            0 => return Some(hasher.finish()),
            count => hasher.write(&chunk[..count]),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::FileStamp;
    use std::fs::{self, File};
    use std::time::{Duration, SystemTime};

    #[test]
    fn only_other_content_outdates_a_file() {
        let dir = std::env::temp_dir().join(format!("kernova-stamp-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("表.xlsx");
        assert_eq!(FileStamp::of(&path), None);
        fs::write(&path, "one").unwrap();
        let stamp = FileStamp::of(&path).unwrap();
        assert!(!stamp.is_outdated(&path));
        // Touched, or written again as it was.
        let later = SystemTime::now() + Duration::from_secs(5);
        let touch = || File::options().write(true).open(&path).unwrap();
        touch().set_modified(later).unwrap();
        assert!(!stamp.is_outdated(&path));
        // As long as it was, and not the same.
        fs::write(&path, "two").unwrap();
        touch().set_modified(later).unwrap();
        assert!(stamp.is_outdated(&path));
        fs::write(&path, "longer").unwrap();
        assert!(stamp.is_outdated(&path));
        fs::remove_file(&path).unwrap();
        assert!(!stamp.is_outdated(&path));
        let _ = fs::remove_dir_all(dir);
    }
}
