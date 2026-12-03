//! [`StateStore`] backed by a JSON file in the app's data directory.
//!
//! Writes are atomic: the state goes to a temporary file in the same
//! directory, is flushed to disk and then renamed over the old file, so a crash
//! never leaves a half-written state. On Unix the file is readable by its owner
//! only. A file whose content is not the current [`AppState`] (corrupt bytes,
//! invalid JSON, an unknown version) is moved to `<file>.bak` and reported, so
//! the caller can start fresh without losing it. A file that cannot be read at
//! all (an I/O error) is left in place and reported as [`StateError::Io`]: the
//! caller must then not save over it.

use std::path::{Path, PathBuf};

use crate::domain::state::{AppState, STATE_VERSION};
use crate::ports::{StateError, StateStore};

pub struct JsonStateFile {
    path: PathBuf,
}

impl JsonStateFile {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Where an unreadable state file is moved.
    pub fn backup_path(&self) -> PathBuf {
        let mut name = self.path.as_os_str().to_owned();
        name.push(".bak");
        PathBuf::from(name)
    }
}

impl StateStore for JsonStateFile {
    fn load(&self) -> Result<Option<AppState>, StateError> {
        // Bytes first: a file that is not UTF-8 is corrupt, not an I/O error,
        // so it is set aside like any other unreadable content.
        let bytes = match std::fs::read(&self.path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            // Left in place: the read may work next time, and the caller must
            // not write over it.
            Err(e) => return Err(io_error("read", &e)),
        };
        let parsed = std::str::from_utf8(&bytes)
            .map_err(|e| StateError::Corrupt(e.to_string()))
            .and_then(parse);
        match parsed {
            Ok(state) => Ok(Some(state)),
            Err(error) => {
                std::fs::rename(&self.path, self.backup_path())
                    .map_err(|e| io_error("move the unreadable state aside", &e))?;
                Err(error)
            }
        }
    }

    fn save(&self, state: &AppState) -> Result<(), StateError> {
        let json = serde_json::to_vec_pretty(state)
            .map_err(|e| StateError::Io(format!("serialize: {e}")))?;
        let dir = match self.path.parent() {
            Some(dir) if !dir.as_os_str().is_empty() => dir.to_path_buf(),
            _ => PathBuf::from("."),
        };
        std::fs::create_dir_all(&dir).map_err(|e| io_error("create directory", &e))?;
        let temp = self.temp_path();
        let written = write_synced(&temp, &json)
            .and_then(|()| std::fs::rename(&temp, &self.path))
            .map_err(|e| io_error("write", &e));
        if written.is_err() {
            let _ = std::fs::remove_file(&temp);
        }
        written?;
        sync_dir(&dir);
        Ok(())
    }
}

impl JsonStateFile {
    fn temp_path(&self) -> PathBuf {
        let mut name = self.path.as_os_str().to_owned();
        name.push(format!(".tmp-{}", std::process::id()));
        PathBuf::from(name)
    }
}

fn parse(text: &str) -> Result<AppState, StateError> {
    #[derive(serde::Deserialize)]
    struct Header {
        version: u32,
    }
    let header: Header =
        serde_json::from_str(text).map_err(|e| StateError::Corrupt(e.to_string()))?;
    if header.version != STATE_VERSION {
        return Err(StateError::UnsupportedVersion(header.version));
    }
    serde_json::from_str(text).map_err(|e| StateError::Corrupt(e.to_string()))
}

fn write_synced(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

/// Makes the rename durable. Best effort: not every platform can open a directory.
fn sync_dir(dir: &Path) {
    #[cfg(unix)]
    if let Ok(handle) = std::fs::File::open(dir) {
        let _ = handle.sync_all();
    }
    #[cfg(not(unix))]
    let _ = dir;
}

/// I/O errors carry the operation and the error, never file contents.
fn io_error(operation: &str, error: &std::io::Error) -> StateError {
    StateError::Io(format!("{operation}: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A unique directory under the system temp dir, removed on drop.
    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let path = std::env::temp_dir().join(format!(
                "puntual-state-test-{}-{nanos}-{name}",
                std::process::id()
            ));
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn entries(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn missing_file_is_a_first_run() {
        let dir = TempDir::new("missing");
        let store = JsonStateFile::new(dir.0.join("state.json"));
        assert_eq!(store.load(), Ok(None));
    }

    #[test]
    fn save_then_load_round_trips_and_leaves_no_temporary_file() {
        let dir = TempDir::new("round-trip");
        let store = JsonStateFile::new(dir.0.join("nested").join("state.json"));
        let mut state = AppState::new(99);
        store.save(&state).unwrap();
        state.settings.dry_run = false;
        store.save(&state).unwrap();
        assert_eq!(store.load(), Ok(Some(state)));
        assert_eq!(entries(&dir.0.join("nested")), ["state.json"]);
    }

    #[cfg(unix)]
    #[test]
    fn saved_file_is_private_to_its_owner() {
        use std::os::unix::fs::PermissionsExt;
        let dir = TempDir::new("mode");
        let store = JsonStateFile::new(dir.0.join("state.json"));
        store.save(&AppState::new(1)).unwrap();
        let mode = std::fs::metadata(store.path())
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[test]
    fn corrupt_file_is_moved_aside_and_reported() {
        let dir = TempDir::new("corrupt");
        let store = JsonStateFile::new(dir.0.join("state.json"));
        std::fs::write(store.path(), "{ not json").unwrap();
        assert!(matches!(store.load(), Err(StateError::Corrupt(_))));
        assert!(!store.path().exists());
        assert_eq!(
            std::fs::read_to_string(store.backup_path()).unwrap(),
            "{ not json"
        );
        // The caller starts fresh: the next load is a first run, and saving works.
        assert_eq!(store.load(), Ok(None));
        store.save(&AppState::new(5)).unwrap();
        assert_eq!(store.load(), Ok(Some(AppState::new(5))));
    }

    #[test]
    fn unknown_version_is_moved_aside_and_reported() {
        let dir = TempDir::new("version");
        let store = JsonStateFile::new(dir.0.join("state.json"));
        let mut future = serde_json::to_value(AppState::new(1)).unwrap();
        future["version"] = 99.into();
        std::fs::write(store.path(), future.to_string()).unwrap();
        assert_eq!(store.load(), Err(StateError::UnsupportedVersion(99)));
        assert!(!store.path().exists());
        assert!(store.backup_path().exists());
    }

    #[test]
    fn bytes_that_are_not_utf8_are_moved_aside_and_reported() {
        let dir = TempDir::new("not-utf8");
        let store = JsonStateFile::new(dir.0.join("state.json"));
        std::fs::write(store.path(), [0xff, 0xfe, b'{']).unwrap();
        assert!(matches!(store.load(), Err(StateError::Corrupt(_))));
        assert!(!store.path().exists());
        assert_eq!(
            std::fs::read(store.backup_path()).unwrap(),
            [0xff, 0xfe, b'{']
        );
        assert_eq!(store.load(), Ok(None));
    }

    #[cfg(unix)]
    #[test]
    fn a_file_that_cannot_be_read_is_reported_and_left_in_place() {
        // A directory where the file should be: reading it fails with an I/O
        // error that is not "not found".
        let dir = TempDir::new("io");
        let store = JsonStateFile::new(dir.0.join("state.json"));
        std::fs::create_dir(store.path()).unwrap();
        assert!(matches!(store.load(), Err(StateError::Io(_))));
        assert!(store.path().is_dir());
        assert!(!store.backup_path().exists());
    }

    #[test]
    fn valid_json_with_the_wrong_shape_is_corrupt() {
        let dir = TempDir::new("shape");
        let store = JsonStateFile::new(dir.0.join("state.json"));
        std::fs::write(store.path(), r#"{"version": 1, "settings": 3}"#).unwrap();
        assert!(matches!(store.load(), Err(StateError::Corrupt(_))));
        assert!(store.backup_path().exists());
    }
}
