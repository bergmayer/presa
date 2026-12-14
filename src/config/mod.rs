//! Configuration management for presa.
//!
//! Handles XDG-compliant paths and TOML configuration loading.

pub mod settings;
mod xdg;

pub use settings::{AlbumLayout, Config, DatedAlbumSort, DeviceSync, PlaybackConfig, UiConfig};
pub use xdg::XdgPaths;

use anyhow::{Result, anyhow};
use std::path::PathBuf;

/// Load configuration from XDG config directory.
///
/// Validates configuration values after loading and replaces
/// invalid values with defaults. Malformed files return an error and remain unchanged.
pub fn load_config() -> Result<Config> {
    let paths = XdgPaths::new("presa");
    paths.ensure_dirs()?;

    let config_path = paths.config_file();

    let (mut config, mut migrated) = read_saved_config(&config_path)?;

    // Validate and fix invalid values
    validate_config(&mut config);

    let mut source_ids = std::collections::HashSet::new();
    for source in &config.folder_sources {
        source.validate()?;
        if !source_ids.insert(&source.id) {
            return Err(anyhow!("Duplicate folder library ID: {}", source.id));
        }
    }
    if config
        .default_folder_source
        .as_ref()
        .is_some_and(|id| !source_ids.contains(id))
    {
        return Err(anyhow!("The default folder library is not configured"));
    }

    let mut nav_ids = std::collections::HashSet::new();
    for source in &config.navidrome_sources {
        source.validate()?;
        if !nav_ids.insert(&source.id) {
            return Err(anyhow!("Duplicate Navidrome account ID"));
        }
    }
    if config
        .default_navidrome
        .as_ref()
        .is_some_and(|selection| !nav_ids.contains(&selection.source_id))
    {
        return Err(anyhow!("The default Navidrome account is not configured"));
    }
    migrated |= canonicalize_navidrome(&mut config)?;
    for recent in config.recent_search_results.values_mut() {
        if recent.len() > crate::app::library_details::RECENT_SEARCH_LIMIT {
            recent.truncate(crate::app::library_details::RECENT_SEARCH_LIMIT);
            migrated = true;
        }
    }
    if migrated {
        save_config(&config)?;
        tracing::info!("Migrated saved library selections and discontinued transports");
    }
    Ok(config)
}

/// Migrate preferences and the last selected folder to the account-wide identity.
pub fn canonicalize_navidrome(config: &mut Config) -> Result<bool> {
    let mut changed = false;
    for source in &mut config.navidrome_sources {
        let selected = config
            .default_navidrome
            .as_mut()
            .filter(|selection| selection.source_id == source.id)
            .and_then(|selection| selection.folder.take());
        changed |= selected.is_some();
        if let Some(id) = &selected
            && !source.libraries.iter().any(|f| &f.id == id)
        {
            source.libraries.push(crate::navidrome::MusicFolder {
                id: id.clone(),
                name: id.clone(),
            });
        }
        let account = source.library_key();
        let analysis = source.analysis_key(None);
        // Keep existing account settings first, followed by the last used folder.
        let folders = selected
            .iter()
            .chain(source.libraries.iter().map(|folder| &folder.id));
        for folder in folders {
            let legacy = source.analysis_key(Some(folder));
            if config.sonic_disabled_libraries.remove(&legacy) {
                config.sonic_disabled_libraries.insert(analysis.clone());
                changed = true;
            }
            if let Some(connection) = config.audiomuse_connections.remove(&legacy) {
                let use_connection = !config.audiomuse_connections.contains_key(&analysis);
                crate::library::credentials::migrate_analysis_folder(
                    &legacy,
                    &analysis,
                    use_connection,
                )?;
                if use_connection {
                    config
                        .audiomuse_connections
                        .insert(analysis.clone(), connection);
                }
                changed = true;
            }
            if let Some(history) = config.description_history.remove(&legacy) {
                let merged = config
                    .description_history
                    .entry(analysis.clone())
                    .or_default();
                for item in history {
                    if !merged.iter().any(|other| other.query == item.query) {
                        merged.push(item);
                    }
                }
                merged.truncate(30);
                changed = true;
            }
            let old = format!("navidrome:{}:{}", source.id, folder);
            if old == account {
                continue;
            }
            if let Some(view) = config.ui.library_view_settings.remove(&old) {
                let merged = config
                    .ui
                    .library_view_settings
                    .entry(account.clone())
                    .or_default();
                merged.artwork_mode = merged.artwork_mode.take().or(view.artwork_mode);
                merged.graphical_artwork_mode = merged
                    .graphical_artwork_mode
                    .take()
                    .or(view.graphical_artwork_mode);
                for (k, v) in view.playlists {
                    merged.playlists.entry(k).or_insert(v);
                }
                for (k, v) in view.columns {
                    merged.columns.entry(k).or_insert(v);
                }
                changed = true;
            }
            if let Some(history) = config.recent_search_results.remove(&old) {
                let merged = config
                    .recent_search_results
                    .entry(account.clone())
                    .or_default();
                for item in history {
                    if !merged.iter().any(|other| other.same_item(&item)) {
                        merged.push(item);
                    }
                }
                merged.truncate(crate::app::library_details::RECENT_SEARCH_LIMIT);
                changed = true;
            }
            if let Some(destination) = config.ui.last_playlist_destinations.remove(&old) {
                config
                    .ui
                    .last_playlist_destinations
                    .entry(account.clone())
                    .or_insert(destination);
                changed = true;
            }
        }
    }
    Ok(changed)
}

/// Remove only the discontinued transport, before typed deserialization. Unknown
/// source kinds and malformed settings must still fail normal validation.
fn parse_config(contents: &str) -> Result<(Config, bool), toml::de::Error> {
    let mut value: toml::Value = toml::from_str(contents)?;
    let mut removed_ids = Vec::new();
    let mut removed = false;
    if let Some(sources) = value
        .get_mut("folder_sources")
        .and_then(toml::Value::as_array_mut)
    {
        sources.retain(|source| {
            if source.get("kind").and_then(toml::Value::as_str) != Some("sftp") {
                return true;
            }
            removed = true;
            if let Some(id) = source.get("id").and_then(toml::Value::as_str) {
                removed_ids.push(id.to_owned());
            }
            false
        });
    }
    if value
        .get("default_folder_source")
        .and_then(toml::Value::as_str)
        .is_some_and(|id| removed_ids.iter().any(|removed| removed == id))
    {
        value
            .as_table_mut()
            .expect("config table")
            .remove("default_folder_source");
    }
    Ok((value.try_into()?, removed))
}

/// Validate config values and replace invalid ones with defaults.
fn validate_config(config: &mut Config) {
    // Volume must be 0.0-1.0
    if !(0.0..=1.0).contains(&config.playback.default_volume) {
        config.playback.default_volume = 0.8;
    }
}

/// Get the path to the config file.
pub fn config_path() -> PathBuf {
    XdgPaths::new("presa").config_file()
}

/// Save configuration to XDG config directory.
///
/// Uses atomic write pattern: writes to temp file first, then renames.
/// This prevents data corruption if the app crashes during write.
pub fn save_config(config: &Config) -> Result<()> {
    save_config_revision(config, next_save_revision())
}

static SAVE_REVISION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
static LAST_SAVE: std::sync::Mutex<u64> = std::sync::Mutex::new(0);

pub(crate) fn next_save_revision() -> u64 {
    SAVE_REVISION.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

pub(crate) fn save_config_revision(config: &Config, revision: u64) -> Result<()> {
    use std::io::Write;
    let mut last = LAST_SAVE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if revision < *last {
        return Ok(());
    }
    *last = revision;
    let paths = XdgPaths::new("presa");
    paths.ensure_dirs()?;
    let contents = toml::to_string(config)?;
    let mut temp = tempfile::NamedTempFile::new_in(&paths.config_dir)?;
    temp.write_all(contents.as_bytes())?;
    temp.persist(paths.config_file())
        .map_err(|error| anyhow!("Failed to save config: {}", error.error))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn removed_transport_preserves_other_libraries_and_settings() {
        let input = r#"
default_folder_source = "old"
[[folder_sources]]
id = "old"
name = "Old remote"
kind = "sftp"
host = "example.test"
[[folder_sources]]
id = "local"
name = "Music"
kind = "local"
path = "/music"
[[folder_sources]]
id = "dav"
name = "Remote"
kind = "webdav"
url = "https://example.test/music/"
[playback]
default_volume = 0.3
"#;
        let (config, migrated) = parse_config(input).unwrap();
        assert!(migrated);
        assert!(config.default_folder_source.is_none());
        assert_eq!(config.folder_sources.len(), 2);
        assert_eq!(config.playback.default_volume, 0.3);
        let (again, migrated) = parse_config(&toml::to_string(&config).unwrap()).unwrap();
        assert!(!migrated);
        assert_eq!(again.folder_sources.len(), 2);
        assert!(parse_config(&input.replace("sftp", "unknown")).is_err());
    }

    #[test]
    fn invalid_and_nonfinite_volume_uses_default() {
        for volume in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, -0.1, 1.1] {
            let mut config = Config::default();
            config.playback.default_volume = volume;
            validate_config(&mut config);
            assert_eq!(config.playback.default_volume, 0.8);
        }
        for volume in [0.0, 0.5, 1.0] {
            let mut config = Config::default();
            config.playback.default_volume = volume;
            validate_config(&mut config);
            assert_eq!(config.playback.default_volume, volume);
        }
    }
}

fn read_saved_config(path: &std::path::Path) -> Result<(Config, bool)> {
    let contents = match std::fs::read_to_string(path) {
        Ok(contents) => contents,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok((Config::default(), false));
        }
        Err(error) => {
            return Err(anyhow!(
                "Cannot read saved settings at {}: {error}",
                path.display()
            ));
        }
    };
    parse_config(&contents).map_err(|error| {
        let offset = error
            .span()
            .map_or(0, |span| span.start.min(contents.len()));
        let line = contents.as_bytes()[..offset]
            .iter()
            .filter(|byte| **byte == b'\n')
            .count()
            + 1;
        anyhow!(
            "Invalid saved settings at {}, line {line}. The file has been retained.",
            path.display()
        )
    })
}

#[cfg(test)]
mod persistence_tests {
    use super::*;
    #[test]
    fn invalid_settings_never_become_a_new_empty_profile() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("config.toml");
        let contents = "[ui\ntheme = 'dark'\n";
        std::fs::write(&path, contents).unwrap();
        assert!(
            read_saved_config(&path)
                .unwrap_err()
                .to_string()
                .contains("line 1")
        );
        assert_eq!(std::fs::read_to_string(&path).unwrap(), contents);
        assert_eq!(std::fs::read_dir(directory.path()).unwrap().count(), 1);
    }
}
