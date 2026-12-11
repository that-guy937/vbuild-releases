//! Recently used files, remembered between runs in `%APPDATA%\VBuild\recent.txt`.

use std::path::{Path, PathBuf};

/// The most that are ever remembered; the menu numbers them 1 to 9.
const STORED: usize = 9;

pub struct Recent {
    files: Vec<PathBuf>,
    store: Option<PathBuf>,
}

impl Recent {
    pub fn load() -> Self {
        let store = std::env::var_os("APPDATA")
            .map(|dir| PathBuf::from(dir).join("VBuild").join("recent.txt"));
        let files = store
            .as_ref()
            .and_then(|path| std::fs::read_to_string(path).ok())
            .map(|text| {
                text.lines()
                    .filter(|line| !line.is_empty())
                    .take(STORED)
                    .map(PathBuf::from)
                    .collect()
            })
            .unwrap_or_default();
        Self { files, store }
    }

    /// Newest first.
    pub fn files(&self) -> &[PathBuf] {
        &self.files
    }

    pub fn add(&mut self, path: &Path) {
        let path = std::path::absolute(path).unwrap_or_else(|_| path.to_owned());
        self.files.retain(|f| *f != path);
        self.files.insert(0, path);
        self.files.truncate(STORED);
        self.save();
    }

    pub fn remove(&mut self, path: &Path) {
        self.files.retain(|f| f != path);
        self.save();
    }

    pub fn clear(&mut self) {
        self.files.clear();
        self.save();
    }

    /// The list is a convenience, so failing to write it is not reported.
    fn save(&self) {
        let Some(store) = &self.store else { return };
        let text: String = self
            .files
            .iter()
            .map(|f| format!("{}\n", f.display()))
            .collect();
        if let Some(dir) = store.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(store, text);
    }
}
