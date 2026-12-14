use presa::app::sources::{ActiveSource, LibraryChoice, manager};
use presa::app::{Action, AppState};
use presa::config::Config;
use presa::library::{FolderLocation, FolderSource};

fn server() -> presa::navidrome::Source {
    presa::navidrome::Source {
        id: "server".into(),
        name: "Music".into(),
        url: "http://127.0.0.1:1".into(),
        username: "fixture".into(),
        libraries: vec![presa::navidrome::MusicFolder {
            id: "one".into(),
            name: "Music".into(),
        }],
    }
}

#[test]
fn unknown_settings_sections_are_ignored_and_saved_sources_round_trip() {
    let mut config: Config = toml::from_str(
        r#"
        [general]
        default_library = "retired"
        [playback]
        gapless = true
        buffer_size_kb = 4096
        default_volume = 0.5
        [ui]
        album_art_size = 42
        [plex]
        server_url = "http://unused.invalid:32400"
        [libraries]
        default_library = "old"
        selected_server = "old-server"
    "#,
    )
    .unwrap();
    assert!(manager::startup_choice(&config).is_none());
    config.navidrome_sources.push(server());
    assert!(
        matches!(manager::startup_choice(&config), Some(LibraryChoice::Navidrome { source }) if source.id == "server")
    );
    let saved = toml::to_string(&config).unwrap();
    assert_eq!(config.playback.default_volume, 0.5);
    for obsolete in [
        "[general]",
        "gapless",
        "buffer_size_kb",
        "album_art_size",
        "[plex]",
    ] {
        assert!(!saved.contains(obsolete));
    }
    assert!(!saved.contains("unused.invalid"));
    let restored: Config = toml::from_str(&saved).unwrap();
    assert_eq!(restored.navidrome_sources[0].id, "server");
}

#[test]
fn last_folder_selection_wins_over_server_fallback() {
    let mut config = Config::default();
    config.navidrome_sources.push(server());
    config.folder_sources.push(FolderSource {
        id: "folder".into(),
        name: "Files".into(),
        location: FolderLocation::Local {
            path: "/fixture".into(),
        },
    });
    config.default_folder_source = Some("folder".into());
    assert!(
        matches!(manager::startup_choice(&config), Some(LibraryChoice::Folder(s)) if s.id == "folder")
    );
}

#[tokio::test]
async fn no_library_requests_are_explicit_errors_without_starting_tasks() {
    let mut state = AppState::new();
    assert!(matches!(state.sources.active, ActiveSource::None));
    assert_eq!(state.view, presa::app::state::View::Browse);
    assert!(presa::app::sources::library_choices(&state).is_empty());
    let mut audio = presa::audio::AudioPlayer::new_without_audio();
    let (tx, mut rx) = tokio::sync::mpsc::channel(4);
    presa::app::dispatch::dispatch_action(
        Action::Data(presa::app::action::DataAction::LoadArtists),
        &mut state,
        &mut audio,
        &mut Config::default(),
        &tx,
    )
    .await
    .unwrap();
    assert!(state.notifications.last_error.is_some());
    assert!(rx.try_recv().is_err());
    assert!(!state.library_loading);
    assert!(!audio.is_playing());
}

#[tokio::test]
async fn switching_accounts_cancels_connection_work() {
    let mut state = AppState::new();
    let task = tokio::spawn(std::future::pending::<()>());
    state.sources.nav_connection_task = Some(presa::app::tasks::TaskLease::new(&task));
    state.advance_connection_generation();
    assert!(state.sources.nav_connection_task.is_none());
    assert!(task.await.unwrap_err().is_cancelled());
}
