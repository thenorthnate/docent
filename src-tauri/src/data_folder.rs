//! Docent's data folder: where the store and the PR worktrees live, and
//! what Settings → Data and Storage says about it.

use std::path::{Path, PathBuf};

/// Docent's data folder, Tauri's per-app data folder named after the bundle
/// identifier. Everything Docent keeps there is found through this type, so
/// the folder Settings shows is the one the store opens.
pub struct DataFolder(PathBuf);

impl DataFolder {
    pub fn new(path: PathBuf) -> Self {
        Self(path)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }

    /// The database file.
    pub fn store_file(&self) -> PathBuf {
        self.0.join("docent.sqlite")
    }

    /// The folder that holds every PR worktree (PLAN §5.7).
    pub fn worktrees(&self) -> PathBuf {
        self.0.join("worktrees")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use docent_store::Store;

    #[tokio::test]
    async fn the_store_opens_in_the_folder_settings_shows() {
        let dir = tempfile::tempdir().expect("temp dir");
        let shown = dir.path().join("com.thenorthnate.docent");
        let folder = DataFolder::new(shown.clone());

        Store::open(&folder.store_file()).await.expect("store opens");

        let entries: Vec<_> = std::fs::read_dir(&shown)
            .expect("the store created the shown folder")
            .map(|entry| entry.expect("entry").file_name())
            .collect();
        assert!(entries.contains(&"docent.sqlite".into()), "{entries:?}");
        assert_eq!(folder.path(), shown);
    }
}
