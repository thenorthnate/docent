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

    /// The webview's own folders on `os` that lie outside the data folder,
    /// so deleting the data folder leaves them behind. They hold the theme
    /// choice (`localStorage`) and the webview's caches.
    pub fn webview_folders(&self, os: &str, dirs: &SystemDirs) -> Vec<PathBuf> {
        let candidates = if os == "macos" {
            // WKWebView picks these itself, named after the bundle id. Under
            // `just dev`, an unbundled binary, it names them after the binary.
            vec![
                dirs.home.join("Library/WebKit").join(&dirs.identifier),
                dirs.cache.clone(),
            ]
        } else {
            // On Windows and Linux, Tauri points the webview at the app's
            // local data folder. On Linux that is the data folder itself.
            vec![dirs.local_data.clone()]
        };
        candidates
            .into_iter()
            .filter(|folder| !folder.starts_with(&self.0))
            .collect()
    }
}

/// What Settings → Data and Storage shows.
#[derive(Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DataAndStorage {
    pub path: PathBuf,
    /// `std::env::consts::OS`, for the reveal button's label.
    pub platform: &'static str,
    pub webview_folders: Vec<PathBuf>,
}

/// The per-user folders Tauri resolves for the app, besides the data folder.
pub struct SystemDirs {
    pub home: PathBuf,
    /// `app_local_data_dir()`.
    pub local_data: PathBuf,
    /// `app_cache_dir()`.
    pub cache: PathBuf,
    /// The bundle identifier.
    pub identifier: String,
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

        Store::open(&folder.store_file())
            .await
            .expect("store opens");

        let entries: Vec<_> = std::fs::read_dir(&shown)
            .expect("the store created the shown folder")
            .map(|entry| entry.expect("entry").file_name())
            .collect();
        assert!(entries.contains(&"docent.sqlite".into()), "{entries:?}");
        assert_eq!(folder.path(), shown);
    }

    fn dirs(local_data: &str, cache: &str) -> SystemDirs {
        SystemDirs {
            home: "/home/mona".into(),
            local_data: local_data.into(),
            cache: cache.into(),
            identifier: "com.thenorthnate.docent".into(),
        }
    }

    #[test]
    fn on_macos_webkit_keeps_its_data_and_caches_outside_the_data_folder() {
        let folder = DataFolder::new(
            "/home/mona/Library/Application Support/com.thenorthnate.docent".into(),
        );
        let dirs = dirs(
            "/home/mona/Library/Application Support/com.thenorthnate.docent",
            "/home/mona/Library/Caches/com.thenorthnate.docent",
        );

        assert_eq!(
            folder.webview_folders("macos", &dirs),
            [
                PathBuf::from("/home/mona/Library/WebKit/com.thenorthnate.docent"),
                PathBuf::from("/home/mona/Library/Caches/com.thenorthnate.docent"),
            ]
        );
    }

    #[test]
    fn on_windows_webview2_keeps_its_data_in_the_local_app_data_folder() {
        let folder =
            DataFolder::new(r"C:\Users\mona\AppData\Roaming\com.thenorthnate.docent".into());
        let dirs = dirs(
            r"C:\Users\mona\AppData\Local\com.thenorthnate.docent",
            r"C:\Users\mona\AppData\Local\com.thenorthnate.docent",
        );

        assert_eq!(
            folder.webview_folders("windows", &dirs),
            [PathBuf::from(
                r"C:\Users\mona\AppData\Local\com.thenorthnate.docent"
            )]
        );
    }

    #[test]
    fn on_linux_the_webview_data_is_inside_the_data_folder() {
        let folder = DataFolder::new("/home/mona/.local/share/com.thenorthnate.docent".into());
        let dirs = dirs(
            "/home/mona/.local/share/com.thenorthnate.docent",
            "/home/mona/.cache/com.thenorthnate.docent",
        );

        assert_eq!(
            folder.webview_folders("linux", &dirs),
            Vec::<PathBuf>::new()
        );
    }
}
