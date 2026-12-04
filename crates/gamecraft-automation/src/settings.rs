//! The player's settings, on the host's side (`docs/design/locale.md`): the language of the
//! interface, the size of its text, the colour palette and reduced motion. They are a person's
//! own, as the controls' bindings are: natively the host keeps them in the config folder
//! ([`controls::config_dir`], `gamecraft/settings.json`), in the browser the page keeps them in
//! its local storage and hands them over. The session holds them ([`Host::session`]).
//!
//! A file that cannot be used changes nothing: the defaults are taken, and the warning says
//! why ([`Host::load_user_settings`]).

#[cfg(not(target_arch = "wasm32"))]
use crate::controls::config_dir;
use crate::host::Host;
use gamecraft_project::Settings;
#[cfg(not(target_arch = "wasm32"))]
use gamecraft_project::{MAX_SETTINGS_BYTES, SETTINGS_FILE};
#[cfg(not(target_arch = "wasm32"))]
use std::path::Path;
use std::path::PathBuf;

/// The user's settings file inside the config folder: `gamecraft/settings.json`.
#[cfg(not(target_arch = "wasm32"))]
pub fn user_settings_file(config_dir: &Path) -> PathBuf {
    config_dir
        .join(crate::controls::USER_DIR)
        .join(SETTINGS_FILE)
}

impl Host {
    /// The session's settings as the text of the user's file.
    pub fn settings_text(&self) -> String {
        self.session().settings().to_text()
    }

    /// Natively, the user's settings from their file in the config folder
    /// ([`config_dir`]): a warning when the file is there and cannot be used (nothing is taken
    /// from a file with an error) or cannot be read, `None` when all is well or there is none.
    /// In the browser there is no file: the page hands them over itself
    /// ([`Host::take_settings_text`]).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn load_user_settings(&mut self) -> Option<String> {
        let path = config_dir().map(|dir| user_settings_file(&dir))?;
        self.read_user_settings(&path)
    }

    /// The user's settings from the file `path`, as [`Host::load_user_settings`] reads them.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn read_user_settings(&mut self, path: &Path) -> Option<String> {
        match read_small(path) {
            Err(why) => Some(why),
            Ok(None) => None,
            Ok(Some(text)) => self.take_settings_text(&text, &path.display().to_string()),
        }
    }

    /// The user's settings from the text of their file (`file` names it in a warning): a
    /// warning when it cannot be used, `None` when all is well. An empty file is the defaults.
    pub fn take_settings_text(&mut self, text: &str, file: &str) -> Option<String> {
        match Settings::parse(text) {
            Ok(settings) => {
                self.session_mut()
                    .set_settings(settings.unwrap_or_default());
                None
            }
            Err(why) => Some(format!(
                "the settings file {file} is not used, and the defaults are: {why}"
            )),
        }
    }

    /// Natively, writes the user's settings to their file in the config folder
    /// ([`config_dir`]) through a temporary file and a rename: the path written, or `None`
    /// where there is no config folder to keep them (and in the browser). The defaults remove
    /// the file.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn save_user_settings(&self) -> Result<Option<PathBuf>, String> {
        let Some(path) = config_dir().map(|dir| user_settings_file(&dir)) else {
            return Ok(None);
        };
        self.write_user_settings(&path)?;
        Ok(Some(path))
    }

    /// Writes the user's settings to `path`, as [`Host::save_user_settings`] does.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn write_user_settings(&self, path: &Path) -> Result<(), String> {
        if self.session().settings().is_default() {
            if path.exists() {
                return std::fs::remove_file(path).map_err(|e| {
                    format!(
                        "the settings file {} cannot be removed: {e}",
                        path.display()
                    )
                });
            }
            return Ok(());
        }
        let parent = path
            .parent()
            .ok_or_else(|| format!("the settings file {} has no folder", path.display()))?;
        std::fs::create_dir_all(parent).map_err(|e| {
            format!(
                "the folder {} for the settings cannot be made: {e}",
                parent.display()
            )
        })?;
        crate::files::write_whole(path, self.settings_text().as_bytes()).map_err(|e| {
            format!(
                "the settings file {} cannot be written: {e}",
                path.display()
            )
        })
    }

    /// In the browser there is no file to read: the page hands the settings over itself.
    #[cfg(target_arch = "wasm32")]
    pub fn load_user_settings(&mut self) -> Option<String> {
        None
    }

    /// In the browser there is no file to write: the page keeps the settings in its local
    /// storage.
    #[cfg(target_arch = "wasm32")]
    pub fn save_user_settings(&self) -> Result<Option<PathBuf>, String> {
        Ok(None)
    }
}

/// The text of a small file: `None` when there is none; an error when it cannot be read or is
/// larger than [`MAX_SETTINGS_BYTES`].
#[cfg(not(target_arch = "wasm32"))]
fn read_small(path: &Path) -> Result<Option<String>, String> {
    let unreadable =
        |e: std::io::Error| format!("the settings file {} cannot be read: {e}", path.display());
    let Ok(metadata) = std::fs::metadata(path) else {
        return Ok(None);
    };
    let size = usize::try_from(metadata.len()).unwrap_or(usize::MAX);
    if size > MAX_SETTINGS_BYTES {
        return Err(format!(
            "the settings file {} is not used, and the defaults are: it is {size} bytes, over \
             the {MAX_SETTINGS_BYTES} read",
            path.display()
        ));
    }
    std::fs::read_to_string(path).map(Some).map_err(unreadable)
}
