use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// A log file that rotates when it reaches a size cap.
///
/// Files are named `<stem>.jsonl`, `<stem>.jsonl.1` (newest rotated) up to
/// `<stem>.jsonl.<max_files>`. The oldest is deleted on rotation, so total disk
/// use stays below `max_bytes * (max_files + 1)`.
#[derive(Debug)]
pub struct RotatingFile {
    dir: PathBuf,
    stem: String,
    max_bytes: u64,
    max_files: usize,
    file: Option<File>,
    written: u64,
}

impl RotatingFile {
    /// Open (creating the directory) for appending.
    pub fn open(dir: &Path, stem: &str, max_bytes: u64, max_files: usize) -> io::Result<Self> {
        fs::create_dir_all(dir)?;
        let mut me = Self {
            dir: dir.to_path_buf(),
            stem: stem.to_string(),
            max_bytes: max_bytes.max(1024),
            max_files,
            file: None,
            written: 0,
        };
        let path = me.active_path();
        let f = OpenOptions::new().create(true).append(true).open(&path)?;
        me.written = f.metadata().map(|m| m.len()).unwrap_or(0);
        me.file = Some(f);
        Ok(me)
    }

    /// Path of the active file.
    pub fn active_path(&self) -> PathBuf {
        self.dir.join(format!("{}.jsonl", self.stem))
    }

    fn rotated_path(&self, n: usize) -> PathBuf {
        self.dir.join(format!("{}.jsonl.{}", self.stem, n))
    }

    fn rotate(&mut self) -> io::Result<()> {
        self.file = None;
        if self.max_files == 0 {
            let _ = fs::remove_file(self.active_path());
        } else {
            let _ = fs::remove_file(self.rotated_path(self.max_files));
            for n in (1..self.max_files).rev() {
                let from = self.rotated_path(n);
                if from.exists() {
                    fs::rename(&from, self.rotated_path(n + 1))?;
                }
            }
            fs::rename(self.active_path(), self.rotated_path(1))?;
        }
        self.file = Some(
            OpenOptions::new()
                .create(true)
                .append(true)
                .open(self.active_path())?,
        );
        self.written = 0;
        Ok(())
    }
}

impl Write for RotatingFile {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if self.written > 0 && self.written + buf.len() as u64 > self.max_bytes {
            self.rotate()?;
        }
        let f = self
            .file
            .as_mut()
            .ok_or_else(|| io::Error::other("log file closed"))?;
        let n = f.write(buf)?;
        self.written += n as u64;
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        match self.file.as_mut() {
            Some(f) => f.flush(),
            None => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotates_and_caps_file_count() {
        let dir = tempfile::tempdir().unwrap();
        let mut w = RotatingFile::open(dir.path(), "t", 1024, 2).unwrap();
        let line = vec![b'x'; 400];
        for _ in 0..20 {
            w.write_all(&line).unwrap();
        }
        w.flush().unwrap();
        let mut names: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        assert_eq!(names, vec!["t.jsonl", "t.jsonl.1", "t.jsonl.2"]);
        for n in &names {
            let len = fs::metadata(dir.path().join(n)).unwrap().len();
            assert!(len <= 1024, "{n} is {len} bytes");
        }
    }

    #[test]
    fn appends_to_existing_file_and_counts_size() {
        let dir = tempfile::tempdir().unwrap();
        {
            let mut w = RotatingFile::open(dir.path(), "t", 2048, 1).unwrap();
            w.write_all(&[b'a'; 1500]).unwrap();
        }
        let mut w = RotatingFile::open(dir.path(), "t", 2048, 1).unwrap();
        w.write_all(&[b'b'; 1000]).unwrap();
        assert!(dir.path().join("t.jsonl.1").exists());
    }

    #[test]
    fn zero_rotated_files_just_truncates() {
        let dir = tempfile::tempdir().unwrap();
        let mut w = RotatingFile::open(dir.path(), "t", 1024, 0).unwrap();
        for _ in 0..10 {
            w.write_all(&[b'x'; 500]).unwrap();
        }
        assert!(!dir.path().join("t.jsonl.1").exists());
        assert!(fs::metadata(dir.path().join("t.jsonl")).unwrap().len() <= 1024);
    }
}
