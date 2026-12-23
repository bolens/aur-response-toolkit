//! Depth-first directory walks that never follow a link below the root.

use std::ffi::OsStr;
use std::fmt;
use std::fs::{self, FileType};
use std::io;
use std::path::{Path, PathBuf};

pub struct Entry {
    path: PathBuf,
    kind: FileType,
    depth: usize,
}

impl Entry {
    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn into_path(self) -> PathBuf {
        self.path
    }

    pub fn file_type(&self) -> FileType {
        self.kind
    }

    pub fn file_name(&self) -> &OsStr {
        self.path.file_name().unwrap_or(self.path.as_os_str())
    }
}

#[derive(Debug)]
pub struct Error {
    path: PathBuf,
    error: io::Error,
}

impl Error {
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "IO error for operation on {}: {}",
            self.path.display(),
            self.error
        )
    }
}

impl std::error::Error for Error {}

/// Visits each directory before what it holds, in the order of file names.
pub struct Walk {
    max_depth: usize,
    /// What is left to visit. The next item is last.
    pending: Vec<Result<Entry, Error>>,
}

impl Walk {
    pub fn new(root: impl AsRef<Path>, max_depth: usize) -> Self {
        let path = root.as_ref().to_path_buf();
        let first = match fs::symlink_metadata(&path) {
            Ok(metadata) => {
                // The root is followed, so a link to nothing is an error.
                match fs::metadata(&path) {
                    Err(error) if metadata.file_type().is_symlink() => Err(Error { path, error }),
                    _ => Ok(Entry {
                        path,
                        kind: metadata.file_type(),
                        depth: 0,
                    }),
                }
            }
            Err(error) => Err(Error { path, error }),
        };
        Self {
            max_depth,
            pending: vec![first],
        }
    }

    fn open(&mut self, entry: &Entry) {
        let children = match fs::read_dir(&entry.path) {
            Ok(children) => children,
            Err(error) => {
                self.pending.push(Err(Error {
                    path: entry.path.clone(),
                    error,
                }));
                return;
            }
        };
        let mut failed = Vec::new();
        let mut found = Vec::new();
        for child in children {
            let child = match child {
                Ok(child) => child,
                Err(error) => {
                    failed.push(Error {
                        path: entry.path.clone(),
                        error,
                    });
                    continue;
                }
            };
            let path = child.path();
            match child.file_type() {
                Ok(kind) => found.push(Entry {
                    path,
                    kind,
                    depth: entry.depth + 1,
                }),
                Err(error) => failed.push(Error { path, error }),
            }
        }
        found.sort_by(|a, b| b.file_name().cmp(a.file_name()));
        for entry in found {
            self.pending.push(Ok(entry));
        }
        for error in failed {
            self.pending.push(Err(error));
        }
    }
}

impl Iterator for Walk {
    type Item = Result<Entry, Error>;

    fn next(&mut self) -> Option<Self::Item> {
        let item = self.pending.pop()?;
        if let Ok(entry) = &item {
            // Only the root may be a link to a directory.
            let directory = entry.kind.is_dir()
                || (entry.depth == 0 && entry.kind.is_symlink() && entry.path.is_dir());
            if directory && entry.depth < self.max_depth {
                self.open(entry);
            }
        }
        Some(item)
    }
}
