use std::path::{Path, PathBuf};

use gpui_kit::Context;

use crate::app_state::AppState;
use crate::notice::NoticeAction;
use crate::support::{self, ClientInfo, SupportBundlePaths};
use crate::support_bundle::{self, SupportBundle};
use calling::DeviceChoice;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct StorageUsage {
    pub sqlite_bytes: u64,
    pub media_cache_bytes: u64,
    pub media_file_count: usize,
}

const DATA_MEDIA_DIRS: &[&str] = &[
    "images",
    "images-personal",
    "opened-pictures",
    "opened-pictures-personal",
    "agent-files",
];
const OS_CACHE_MEDIA_DIRS: &[&str] = &["demo-emoticons", "mermaid"];
const SQLITE_FILES: &[&str] = &[
    "cache.sqlite3",
    "cache.sqlite3-wal",
    "cache.sqlite3-shm",
    "cache-personal.sqlite3",
    "cache-personal.sqlite3-wal",
    "cache-personal.sqlite3-shm",
];

fn media_cache_dirs(account: &store::account::Account) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(data_dir) = account.data_local_dir() {
        for name in DATA_MEDIA_DIRS {
            dirs.push(data_dir.join(name));
        }
    }
    if let Some(os_dirs) = account.dirs() {
        let cache = os_dirs.cache_dir();
        for name in OS_CACHE_MEDIA_DIRS {
            dirs.push(cache.join(name));
        }
    }
    dirs
}

fn dir_usage(path: &Path) -> (usize, u64) {
    let Ok(entries) = std::fs::read_dir(path) else {
        return (0, 0);
    };
    let mut files = 0usize;
    let mut bytes = 0u64;
    for entry in entries.flatten() {
        let entry_path = entry.path();
        if entry_path.is_dir() {
            let (f, b) = dir_usage(&entry_path);
            files += f;
            bytes += b;
        } else if entry_path.extension().is_none_or(|ext| ext != "part")
            && let Ok(meta) = entry.metadata()
        {
            files += 1;
            bytes += meta.len();
        }
    }
    (files, bytes)
}

fn clear_dir(path: &Path) -> (usize, u64) {
    let Ok(entries) = std::fs::read_dir(path) else {
        return (0, 0);
    };
    let mut files = 0usize;
    let mut bytes = 0u64;
    for entry in entries.flatten() {
        let entry_path = entry.path();
        if entry_path.is_dir() {
            let (f, b) = clear_dir(&entry_path);
            files += f;
            bytes += b;
            let _ = std::fs::remove_dir(&entry_path);
        } else if entry_path.extension().is_none_or(|ext| ext != "part") {
            let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
            if std::fs::remove_file(&entry_path).is_ok() {
                files += 1;
                bytes += size;
            }
        }
    }
    (files, bytes)
}

fn sqlite_usage(account: &store::account::Account, database: Option<&Path>) -> u64 {
    if let Some(db) = database {
        let mut total = 0u64;
        for suffix in ["", "-wal", "-shm"] {
            let path = PathBuf::from(format!("{}{suffix}", db.display()));
            if let Ok(meta) = std::fs::metadata(&path) {
                total += meta.len();
            }
        }
        return total;
    }
    let Some(data_dir) = account.data_local_dir() else {
        return 0;
    };
    SQLITE_FILES
        .iter()
        .filter_map(|name| std::fs::metadata(data_dir.join(name)).ok())
        .map(|meta| meta.len())
        .sum()
}

fn compute_storage_usage(
    account: &store::account::Account,
    database: Option<&Path>,
) -> StorageUsage {
    let sqlite_bytes = sqlite_usage(account, database);
    let (media_file_count, media_cache_bytes) = media_cache_dirs(account)
        .into_iter()
        .map(|dir| dir_usage(&dir))
        .fold((0usize, 0u64), |(f1, b1), (f2, b2)| (f1 + f2, b1 + b2));
    StorageUsage {
        sqlite_bytes,
        media_cache_bytes,
        media_file_count,
    }
}

fn clear_media_dirs(dirs: &[PathBuf]) -> (usize, u64) {
    dirs.iter()
        .map(|dir| clear_dir(dir))
        .fold((0usize, 0u64), |(f1, b1), (f2, b2)| (f1 + f2, b1 + b2))
}

impl AppState {
    pub fn client_info(&self) -> ClientInfo {
        let locale = app_base::ui_locale::effective_locale(app_base::ui_locale::load(&self.store));
        ClientInfo::capture(
            env!("CARGO_PKG_VERSION"),
            locale,
            self.directory.me.is_some(),
            self.call_report_enabled,
            device_label(&self.call_input),
            device_label(&self.call_output),
            device_label(&self.call_camera),
        )
    }

    pub fn create_support_bundle(&self) -> Result<SupportBundle, String> {
        let data_dir =
            support::local_data_dir().ok_or_else(|| "data directory unavailable".to_owned())?;
        support_bundle::write_support_bundle(&data_dir, &self.client_info())
            .map_err(|error| error.to_string())
    }

    pub fn github_issue_url_for_bundle(&self, bundle: &SupportBundle) -> String {
        support::issue_url(
            &self.client_info(),
            &SupportBundlePaths {
                directory: bundle.directory.clone(),
                folder_name: bundle.folder_name.clone(),
            },
        )
    }

    pub fn reveal_support_bundle(bundle: &SupportBundle) {
        crate::downloads::reveal_in_file_manager(&bundle.directory);
    }

    pub fn open_logs_folder(&mut self, cx: &mut Context<Self>) {
        let directory = support::local_data_dir().or_else(app_base::diagnostics::directory);
        self.open_local_folder(directory, cx);
    }

    pub fn open_local_folder(&mut self, folder: Option<PathBuf>, cx: &mut Context<Self>) {
        match support::available_folder(folder) {
            Some(folder) => cx.open_with_system(&folder),
            None => self.raise_notice(
                app_base::ui_locale::tr("settings.help.open_folder_failed"),
                None,
                cx,
            ),
        }
    }

    pub fn open_github_issue_with_bundle(&mut self, cx: &mut Context<Self>) -> Result<(), String> {
        let bundle = self.create_support_bundle()?;
        let url = self.github_issue_url_for_bundle(&bundle);
        let folder = bundle.directory.clone();
        crate::external_browser::open_url(cx, &self.store, &url);
        let action = NoticeAction::new(
            &app_base::ui_locale::tr("state.support.open_folder"),
            move |_, _| {
                crate::downloads::reveal_in_file_manager(&folder);
            },
        );
        self.raise_notice(
            app_base::ui_locale::tr_with(
                "state.support.package_ready",
                &[("folder", &bundle.folder_name)],
            ),
            Some(action),
            cx,
        );
        Ok(())
    }

    pub fn diagnostics_enabled(&self) -> bool {
        app_base::diagnostics::is_enabled()
    }

    pub fn set_diagnostics_enabled(&mut self, on: bool, cx: &mut Context<Self>) {
        app_base::diagnostics::set_enabled(on);
        let _ = self.store.set_meta(
            app_base::diagnostics::DIAGNOSTICS_SETTING_KEY,
            if on { "1" } else { "0" },
        );
        if on {
            app_base::support::record_startup_client_line(
                env!("CARGO_PKG_VERSION"),
                app_base::ui_locale::effective_locale(app_base::ui_locale::load(&self.store)),
                self.directory.me.is_some(),
                self.call_report_enabled,
            );
        }
        self.changed(cx);
    }

    pub fn clear_diagnostic_logs(&mut self, cx: &mut Context<Self>) {
        if let Err(error) = app_base::diagnostics::clear_logs() {
            app_base::diagnostics::record(format!("clear logs: {error}"));
        }
        self.changed(cx);
    }

    pub fn storage_usage(&self) -> StorageUsage {
        compute_storage_usage(&self.account, self.database.as_deref())
    }

    pub fn clear_media_cache(&mut self, cx: &mut Context<Self>) -> (usize, u64) {
        let (indexed_files, indexed_bytes) = self.saved_pictures.clear();
        let (dir_files, dir_bytes) = clear_media_dirs(&media_cache_dirs(&self.account));
        let total_files = indexed_files + dir_files;
        let total_bytes = indexed_bytes + dir_bytes;
        let message = if total_files == 0 {
            app_base::ui_locale::tr("settings.help.clear_media_cache_empty")
        } else {
            app_base::ui_locale::tr_with(
                "settings.help.clear_media_cache_done",
                &[
                    ("size", &support::format_bytes(total_bytes)),
                    ("count", &total_files.to_string()),
                ],
            )
        };
        self.raise_notice(message, None, cx);
        self.changed(cx);
        (total_files, total_bytes)
    }
}

fn device_label(choice: &DeviceChoice) -> String {
    match choice {
        DeviceChoice::SystemDefault => "default".to_owned(),
        DeviceChoice::Device(key) if key.is_empty() => "none".to_owned(),
        DeviceChoice::Device(_) => "selected".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use gpui_kit::{AppContext as _, TestAppContext};
    use store::Store;

    use super::{clear_media_dirs, dir_usage};
    use crate::app_state::{AppState, Mode};

    #[test]
    fn measures_and_clears_only_media_cache_preserving_sqlite_and_contacts() {
        let temp = tempfile::tempdir().unwrap();
        let data = temp.path();
        let db = data.join("cache.sqlite3");
        let contacts = data.join("contacts.toml");
        let images = data.join("images");
        let opened = data.join("opened-pictures");
        std::fs::create_dir_all(&images).unwrap();
        std::fs::create_dir_all(&opened).unwrap();
        std::fs::write(&db, vec![1u8; 4096]).unwrap();
        std::fs::write(&contacts, b"alias = 'test'").unwrap();
        std::fs::write(images.join("pic1.png"), vec![2u8; 1000]).unwrap();
        std::fs::write(images.join("downloading.part"), vec![3u8; 50]).unwrap();
        std::fs::write(opened.join("view.jpg"), vec![4u8; 2500]).unwrap();

        let (count, bytes) = clear_media_dirs(&[images.clone(), opened.clone()]);
        assert_eq!(count, 2);
        assert_eq!(bytes, 3500);
        assert!(db.exists(), "SQLite DB must never be deleted");
        assert!(contacts.exists(), "contacts.toml must never be deleted");
        assert!(
            images.join("downloading.part").exists(),
            ".part files in flight must be preserved"
        );
        assert_eq!(dir_usage(&images), (0, 0));
        assert_eq!(dir_usage(&opened), (0, 0));
    }

    #[gpui_kit::test]
    fn an_unavailable_folder_raises_a_notice(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("file");
        std::fs::write(&file, "").unwrap();
        let store = Arc::new(Store::open_in_memory().unwrap());
        let app = cx.update(|cx| cx.new(|_| AppState::new(store, Mode::default())));
        cx.update(|cx| {
            app.update(cx, |state, cx| {
                let notices = state.notice_count;
                state.open_local_folder(None, cx);
                assert_eq!(state.notice_count, notices + 1);
                state.open_local_folder(Some(file.join("data")), cx);
                assert_eq!(state.notice_count, notices + 2);
            })
        });
    }
}
