use std::{fs, path::PathBuf, time::SystemTime};

// A local build may replace the app at the same path and version while macOS
// keeps the previous binary and its embedded tools running.
#[derive(PartialEq)]
pub struct Installation {
    path: PathBuf,
    modified: SystemTime,
    size: u64,
    #[cfg(unix)]
    inode: u64,
}

impl Installation {
    pub fn capture(path: PathBuf) -> std::io::Result<Self> {
        let file = fs::metadata(&path)?;
        Ok(Self {
            path,
            modified: file.modified()?,
            size: file.len(),
            #[cfg(unix)]
            inode: std::os::unix::fs::MetadataExt::ino(&file),
        })
    }

    pub fn replaced(&self) -> bool {
        Self::capture(self.path.clone()).is_ok_and(|installed| installed != *self)
    }
}

#[test]
fn recognizes_replacement_at_same_path() {
    let path = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    let replacement = path.with_extension("next");
    fs::write(&path, b"old").unwrap();
    let running = Installation::capture(path.clone()).unwrap();
    assert!(!running.replaced());
    fs::write(&replacement, b"new").unwrap();
    fs::rename(&replacement, &path).unwrap();
    assert!(running.replaced());
    assert!(!Installation::capture(path.clone()).unwrap().replaced());
    fs::remove_file(path).unwrap();
    assert!(!running.replaced());
}
