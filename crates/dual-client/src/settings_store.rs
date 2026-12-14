//! Small local preference store, separate from the rule session and render loop.
//! Only explicit volume changes cause a write; no per-frame disk reads.
use std::{
    ffi::OsString,
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

use crate::settings::AudioSettings;

const MAX_BYTES: u64 = 128;
const HEADER: &str = "dual-settings-v1\n";
static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

fn absolute(value: Option<OsString>) -> Option<PathBuf> {
    value.map(PathBuf::from).filter(|path| path.is_absolute())
}

/// Empty explicit override disables persistence (e.g. isolated smoke tests).
/// Never use an implicit relative path or write into the game's working directory.
fn configured_path(
    os: &str,
    env: impl Fn(&str) -> Option<OsString>,
) -> io::Result<Option<PathBuf>> {
    if let Some(value) = env("DUAL_SETTINGS_PATH") {
        if value.is_empty() {
            return Ok(None);
        }
        let path = PathBuf::from(value);
        if !path.is_absolute() || path.file_name().is_none() {
            return Err(invalid("DUAL_SETTINGS_PATH must name an absolute file"));
        }
        return Ok(Some(path));
    }
    let directory = match os {
        "windows" => absolute(env("LOCALAPPDATA")).map(|p| p.join("Dual")),
        "macos" => absolute(env("HOME")).map(|p| p.join("Library/Application Support/Dual")),
        "linux" => absolute(env("XDG_CONFIG_HOME"))
            .or_else(|| absolute(env("HOME")).map(|p| p.join(".config")))
            .map(|p| p.join("dual")),
        _ => None,
    };
    Ok(directory.map(|p| p.join("settings-v1.conf")))
}

fn decode(bytes: &[u8]) -> io::Result<AudioSettings> {
    if bytes.len() as u64 > MAX_BYTES {
        return Err(invalid("settings exceed size limit"));
    }
    let text = std::str::from_utf8(bytes).map_err(|_| invalid("settings are not UTF-8"))?;
    let value = text
        .strip_prefix(HEADER)
        .and_then(|s| s.strip_prefix("volume="))
        .and_then(|s| s.strip_suffix('\n'))
        .ok_or_else(|| invalid("unknown settings format"))?;
    let percent = match value {
        "0" => 0,
        "50" => 50,
        "100" => 100,
        _ => return Err(invalid("unsupported volume level")),
    };
    AudioSettings::from_percent(percent).ok_or_else(|| invalid("unsupported volume level"))
}

fn read_settings(path: &Path) -> io::Result<AudioSettings> {
    // Settings are ordinary small files, not devices, pipes or symlinks.
    if !fs::symlink_metadata(path)?.is_file() {
        return Err(invalid("settings path is not a regular file"));
    }
    let mut bytes = Vec::new();
    File::open(path)?
        .take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)?;
    decode(&bytes)
}

fn write_settings(path: &Path, settings: AudioSettings) -> io::Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| invalid("settings parent absent"))?;
    fs::create_dir_all(parent)?;
    match fs::symlink_metadata(path) {
        Ok(metadata) if !metadata.is_file() => {
            return Err(invalid("settings path is not a regular file"));
        }
        Ok(_) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    // A unique same-directory temp file avoids partially overwriting the
    // existing configuration. Close the handle before rename on Windows.
    // Each successful rename is a complete file; concurrent instances use
    // last successful writer semantics, not a shared live preference state.
    for _ in 0..32 {
        let suffix = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
        let temp = parent.join(format!(
            ".dual-settings-{}-{suffix}.tmp",
            std::process::id()
        ));
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = match options.open(&temp) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        };
        let result = (|| {
            writeln!(file, "{HEADER}volume={}", settings.percent())?;
            file.sync_all()?;
            drop(file);
            fs::rename(&temp, path)
        })();
        if result.is_err() {
            let _ = fs::remove_file(&temp);
        }
        return result;
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "settings temp name exhausted",
    ))
}

pub(super) struct SettingsStore {
    path: Option<PathBuf>,
    observed: AudioSettings,
}

impl SettingsStore {
    pub(super) fn open() -> Self {
        let path = match configured_path(std::env::consts::OS, |name| std::env::var_os(name)) {
            Ok(path) => path,
            Err(error) => {
                eprintln!("Dual settings disabled: {error}");
                None
            }
        };
        Self::at(path)
    }

    fn at(path: Option<PathBuf>) -> Self {
        let mut store = Self {
            path,
            observed: AudioSettings::default(),
        };
        if let Some(path) = &store.path {
            match read_settings(path) {
                Ok(settings) => store.observed = settings,
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => {
                    // Preserve unreadable or unsupported files. Do not erase a
                    // newer format or a corrupt original on the next UI action.
                    eprintln!(
                        "Dual settings load failed; using defaults without persistence: {error}"
                    );
                    store.path = None;
                }
            }
        }
        store
    }

    pub(super) fn settings(&self) -> AudioSettings {
        self.observed
    }

    pub(super) fn save_if_changed(&mut self, settings: AudioSettings) -> io::Result<()> {
        if self.observed == settings {
            return Ok(());
        }
        // Even after an I/O error, don't retry on every render frame. Another
        // explicit user change can try again. The in-memory value still works.
        self.observed = settings;
        if let Some(path) = &self.path {
            write_settings(path, settings)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Scratch(PathBuf);

    impl Scratch {
        fn new() -> Self {
            let seq = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir()
                .join(format!("dual-settings-test-{}-{seq}", std::process::id()));
            fs::create_dir(&path).unwrap();
            Self(path)
        }

        fn path(&self) -> PathBuf {
            self.0.join("prefs/settings.conf")
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn volume(percent: u8) -> AudioSettings {
        AudioSettings::from_percent(percent).unwrap()
    }

    #[test]
    fn missing_settings_are_defaults_without_implicit_write() {
        let scratch = Scratch::new();
        let path = scratch.path();
        let mut store = SettingsStore::at(Some(path.clone()));
        assert_eq!(store.settings(), volume(100));
        store.save_if_changed(volume(100)).unwrap();
        assert!(!path.exists());
    }

    #[test]
    fn three_levels_roundtrip_and_reopen() {
        let scratch = Scratch::new();
        let path = scratch.path();
        let mut store = SettingsStore::at(Some(path.clone()));
        for level in [50, 0, 100] {
            store.save_if_changed(volume(level)).unwrap();
            assert_eq!(
                SettingsStore::at(Some(path.clone())).settings(),
                volume(level)
            );
            assert_eq!(
                fs::read_to_string(&path).unwrap(),
                format!("{HEADER}volume={level}\n")
            );
            assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
        }
    }

    #[test]
    fn strict_format_and_bounded_input() {
        for bytes in [
            b"dual-settings-v2\nvolume=50\n".as_slice(),
            b"dual-settings-v1\nvolume=25\n",
            b"dual-settings-v1\nvolume=50\nvolume=0\n",
            b"dual-settings-v1\nvolume=050\n",
            b"dual-settings-v1\nvolume=50",
            b"\xff",
            &[b'x'; 129],
        ] {
            assert!(decode(bytes).is_err());
        }
    }

    #[test]
    fn corrupt_or_future_format_is_preserved() {
        let scratch = Scratch::new();
        let path = scratch.path();
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let data = b"dual-settings-v2\nvolume=25\n";
        fs::write(&path, data).unwrap();
        let mut store = SettingsStore::at(Some(path.clone()));
        assert_eq!(store.settings(), volume(100));
        store.save_if_changed(volume(0)).unwrap();
        assert_eq!(store.settings(), volume(0));
        assert_eq!(fs::read(&path).unwrap(), data);
    }

    #[test]
    fn disabled_store_keeps_only_in_memory_value() {
        let mut store = SettingsStore::at(None);
        store.save_if_changed(volume(50)).unwrap();
        assert_eq!(store.settings(), volume(50));
    }

    #[test]
    fn failed_write_is_not_retried_until_next_change() {
        let scratch = Scratch::new();
        let path = scratch.path();
        let mut store = SettingsStore::at(Some(path.clone()));
        fs::write(path.parent().unwrap(), b"not a directory").unwrap();
        assert!(store.save_if_changed(volume(0)).is_err());
        assert_eq!(store.settings(), volume(0));
        fs::remove_file(path.parent().unwrap()).unwrap();
        store.save_if_changed(volume(0)).unwrap();
        assert!(!path.exists());
        store.save_if_changed(volume(50)).unwrap();
        assert_eq!(read_settings(&path).unwrap(), volume(50));
    }

    #[test]
    fn replacement_failure_does_not_remove_an_existing_directory() {
        let scratch = Scratch::new();
        let path = scratch.path();
        let mut store = SettingsStore::at(Some(path.clone()));
        fs::create_dir_all(&path).unwrap();
        assert!(store.save_if_changed(volume(0)).is_err());
        assert!(path.is_dir());
    }

    #[cfg(unix)]
    #[test]
    fn symlink_is_never_used_as_settings_file() {
        let scratch = Scratch::new();
        let path = scratch.path();
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let original = scratch.0.join("original");
        fs::write(&original, b"untouched").unwrap();
        std::os::unix::fs::symlink(&original, &path).unwrap();
        let mut store = SettingsStore::at(Some(path));
        store.save_if_changed(volume(0)).unwrap();
        assert_eq!(fs::read(original).unwrap(), b"untouched");
    }

    #[test]
    fn platform_paths_and_override_are_explicit() {
        let scratch = Scratch::new();
        let root = scratch.0.clone();
        let lookup = |name: &str| match name {
            "HOME" => Some(root.clone().into_os_string()),
            "LOCALAPPDATA" => Some(root.join("appdata").into_os_string()),
            "XDG_CONFIG_HOME" => Some(root.join("xdg").into_os_string()),
            _ => None,
        };
        assert_eq!(
            configured_path("linux", lookup).unwrap(),
            Some(root.join("xdg/dual/settings-v1.conf"))
        );
        assert_eq!(
            configured_path("macos", lookup).unwrap(),
            Some(root.join("Library/Application Support/Dual/settings-v1.conf"))
        );
        assert_eq!(
            configured_path("windows", lookup).unwrap(),
            Some(root.join("appdata/Dual/settings-v1.conf"))
        );
        let fallback = |name: &str| match name {
            "HOME" => Some(root.clone().into_os_string()),
            "XDG_CONFIG_HOME" => Some("relative".into()),
            _ => None,
        };
        assert_eq!(
            configured_path("linux", fallback).unwrap(),
            Some(root.join(".config/dual/settings-v1.conf"))
        );
        assert_eq!(configured_path("linux", |_| None).unwrap(), None);
        assert_eq!(configured_path("other", lookup).unwrap(), None);
        let override_path = root.join("other.conf");
        assert_eq!(
            configured_path("linux", |_| Some(override_path.clone().into_os_string())).unwrap(),
            Some(override_path)
        );
        assert_eq!(configured_path("linux", |_| Some("".into())).unwrap(), None);
        assert!(configured_path("linux", |_| Some("relative.conf".into())).is_err());
    }
}
