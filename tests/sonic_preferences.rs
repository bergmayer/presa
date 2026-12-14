use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use presa::app::action::{DataAction, QueueAction, RadioAction, SearchAction};
use presa::app::handlers::{key_input, mouse_input};
use presa::app::sources::{
    self, ActiveSource, LibraryChoice, SourceAction, manager, navidrome::Session, sonic,
};
use presa::app::state::{SettingsFocus, SettingsSection, View};
use presa::app::{Action, AppState};
use presa::config::Config;
use presa::navidrome::{Client, Source};
use ratatui::{Terminal, backend::TestBackend};

fn source() -> Source {
    Source {
        id: "nav".into(),
        name: "Music".into(),
        url: "http://127.0.0.1:1".into(),
        username: "fixture".into(),
        libraries: vec![],
    }
}
fn nav_state(folder: Option<String>) -> (AppState, LibraryChoice) {
    let source = source();
    let choice = LibraryChoice::Navidrome {
        source: source.clone(),
    };
    let mut state = AppState::new();
    state.sources.navidrome.push(source.clone());
    state.sources.active = ActiveSource::Navidrome(Box::new(Session {
        client: Client::new(&source, "fixture".into(), folder).unwrap(),
        source,
        extensions: std::collections::HashSet::from(["sonicSimilarity".into()]),
    }));
    (state, choice)
}
fn disable(state: &mut AppState, choice: &LibraryChoice) {
    let key = sonic::choice_key(choice, state).unwrap();
    state.sources.sonic_disabled_libraries.insert(key);
}

#[test]
fn single_folder_migration_preserves_disabled_sonic_and_default_selection() {
    let legacy_key =
        serde_json::to_string(&("navidrome", "nav", "http://127.0.0.1:1", "fixture", "one"))
            .unwrap();
    let mut source = source();
    source.libraries.push(presa::navidrome::MusicFolder {
        id: "one".into(),
        name: "Music Library".into(),
    });
    let mut config = Config {
        navidrome_sources: vec![source.clone()],
        sonic_disabled_libraries: [legacy_key].into(),
        default_navidrome: Some(presa::navidrome::Selection {
            source_id: source.id.clone(),
            folder: Some("one".into()),
        }),
        ..Default::default()
    };
    assert!(presa::config::canonicalize_navidrome(&mut config).unwrap());
    assert!(!presa::config::canonicalize_navidrome(&mut config).unwrap());
    assert_eq!(
        config.default_navidrome.as_ref().unwrap().folder.as_deref(),
        None
    );
    let (mut restored, choice) = nav_state(None);
    manager::initialize(&mut restored, &config);
    assert!(!sonic::enabled(&restored));
    assert!(
        restored
            .sources
            .sonic_disabled_libraries
            .contains(&sonic::choice_key(&choice, &restored).unwrap())
    );
}

#[test]
fn last_selected_folder_preserves_analysis_connection_and_credentials_across_restarts() {
    let mut source = source();
    source.id = uuid::Uuid::new_v4().to_string();
    source.libraries = ["a", "b"]
        .into_iter()
        .map(|s| presa::navidrome::MusicFolder {
            id: s.into(),
            name: s.into(),
        })
        .collect();
    let key = |folder: Option<&str>| {
        serde_json::to_string(&(
            "navidrome",
            &source.id,
            &source.url,
            &source.username,
            folder,
        ))
        .unwrap()
    };
    let mut config = Config {
        navidrome_sources: vec![source.clone()],
        default_navidrome: Some(presa::navidrome::Selection {
            source_id: source.id.clone(),
            folder: Some("b".into()),
        }),
        ..Default::default()
    };
    for id in ["a", "b"] {
        let key = key(Some(id));
        config.audiomuse_connections.insert(
            key.clone(),
            presa::audiomuse::Connection {
                url: source.url.clone(),
                username: "fixture".into(),
                server: id.into(),
            },
        );
        presa::library::credentials::save_source("audiomuse", &key, id.into()).unwrap();
    }
    let before = config.clone();
    assert!(presa::config::canonicalize_navidrome(&mut config).unwrap());
    // Replaying the old config models an interrupted save after the credential move.
    let mut retry = before;
    assert!(presa::config::canonicalize_navidrome(&mut retry).unwrap());
    assert!(!presa::config::canonicalize_navidrome(&mut retry).unwrap());
    let account = key(None);
    assert_eq!(retry.audiomuse_connections.len(), 1);
    assert_eq!(retry.audiomuse_connections[&account].server, "b");
    assert_eq!(
        presa::library::credentials::load_source("audiomuse", &account)
            .unwrap()
            .unwrap()
            .as_str(),
        "b"
    );
    for id in ["a", "b"] {
        assert!(
            presa::library::credentials::load_source("audiomuse", &key(Some(id)))
                .unwrap()
                .is_none()
        );
    }
}

fn load_stations(state: &mut AppState) {
    let (tx, _rx) = tokio::sync::mpsc::channel(16);
    sources::navidrome::intercept(
        &presa::app::action::BrowseAction::LoadStations.into(),
        state,
        &tx,
    );
}

#[test]
fn preferences_survive_config_round_trip_and_are_library_scoped() {
    let (mut state, choice) = nav_state(None);
    assert!(sonic::enabled(&state));
    disable(&mut state, &choice);
    let config = Config {
        sonic_disabled_libraries: state.sources.sonic_disabled_libraries.clone(),
        ..Default::default()
    };
    let restored: Config = toml::from_str(&toml::to_string(&config).unwrap()).unwrap();
    let (mut restored_state, _) = nav_state(None);
    manager::initialize(&mut restored_state, &restored);
    assert!(!sonic::enabled(&restored_state));
    let (mut other, _) = nav_state(Some("one".into()));
    manager::initialize(&mut other, &restored);
    assert!(sonic::enabled(&other));
    let (mut other, _) = nav_state(None);
    other.sources.active = ActiveSource::None;
    manager::initialize(&mut other, &restored);
    assert!(!sonic::enabled(&other));
    assert!(
        toml::from_str::<Config>("")
            .unwrap()
            .sonic_disabled_libraries
            .is_empty()
    );
}

#[tokio::test]
async fn disabled_commands_neither_start_requests_nor_change_the_queue() {
    let (mut state, choice) = nav_state(None);
    disable(&mut state, &choice);
    let mut audio = presa::audio::AudioPlayer::new_without_audio();

    let (tx, mut rx) = tokio::sync::mpsc::channel(16);
    for action in [
        DataAction::LoadTrackPaneSimilar {
            rating_key: "track".into(),
        }
        .into(),
        DataAction::LoadSimilarTracks {
            rating_key: "track".into(),
            title: "Track".into(),
        }
        .into(),
        SearchAction::OpenAdventureLauncher.into(),
        RadioAction::PlayStation("nav-radio/stayClose".into()).into(),
        RadioAction::PlayStation("nav-radio/sonic".into()).into(),
        RadioAction::StartSonicRadio(Box::default()).into(),
        QueueAction::RemixStretch.into(),
    ] {
        presa::app::dispatch::dispatch_action(
            action,
            &mut state,
            &mut audio,
            &mut Config::default(),
            &tx,
        )
        .await
        .unwrap();
    }
    assert!(state.sources.nav_tasks.is_empty());
    assert!(state.track_pane_similar_loading.is_empty());
    assert!(state.popups.adventure_launcher().is_none());
    assert!(state.queue.tracks.is_empty());
    assert!(rx.try_recv().is_err());
    for action in [
        RadioAction::PlayStation("nav-radio/randomAlbum".into()).into(),
        QueueAction::RemixShuffle.into(),
    ] {
        assert!(!sonic::action_blocked(&state, &action));
    }
}

#[test]
fn disabled_sonic_tools_cannot_run_and_sonic_stations_are_hidden() {
    let (mut state, choice) = nav_state(None);
    state.view = View::Queue;
    // The stations under test require a catalog with enough playable artists.
    use presa::library::models::{Album, Track};
    use presa::services::radio::{Availability, MIN_RANDOM_ARTIST_TRACKS, MIN_STATION_ARTISTS};
    let albums: Vec<_> = (0..MIN_STATION_ARTISTS)
        .map(|i| Album {
            rating_key: format!("album-{i}"),
            parent_rating_key: Some(format!("artist-{i}")),
            ..Default::default()
        })
        .collect();
    let tracks: Vec<_> = albums
        .iter()
        .flat_map(|album| {
            (0..MIN_RANDOM_ARTIST_TRACKS).map(move |n| Track {
                rating_key: format!("{}-{n}", album.rating_key),
                parent_rating_key: Some(album.rating_key.clone()),
                grandparent_rating_key: album.parent_rating_key.clone(),
                ..Default::default()
            })
        })
        .collect();
    state.library.radio_availability = Availability::build(&tracks, &albums).into();
    load_stations(&mut state);
    assert!(
        state.station_nav.columns[0]
            .stations()
            .iter()
            .any(|s| s.key == "nav-radio/sonic")
    );
    disable(&mut state, &choice);
    sonic::reconcile(&mut state);
    assert!(
        state.station_nav.columns[0]
            .stations()
            .iter()
            .any(|s| s.key == "nav-radio/randomAlbum")
    );
    assert!(
        state.station_nav.columns[0]
            .stations()
            .iter()
            .any(|s| s.key == "nav-radio/randomArtist")
    );
    assert!(
        !state
            .station_nav
            .columns
            .iter()
            .flat_map(|c| c.stations())
            .any(sonic::station_requires_sonic)
    );
    let entries = presa::app::command_palette::materialize_entries(&state);
    use presa::app::state::PaletteCommandKind;
    let disabled: Vec<_> = entries
        .into_iter()
        .filter(|entry| {
            matches!(
                entry.command,
                PaletteCommandKind::RemixGemini
                    | PaletteCommandKind::RemixStretch
                    | PaletteCommandKind::SonicAdventure
            )
        })
        .collect();
    assert!(!disabled.is_empty());
    for entry in disabled {
        assert!(presa::app::command_catalog::disabled_reason(&state, &entry.command).is_some());
        assert!(presa::app::command_palette::run(entry.command, &mut state).is_empty());
    }
    let contexts =
        presa::app::track_context::track_context_entries(&state, &Default::default(), false);
    assert!(
        !contexts
            .iter()
            .any(|e| e.label.contains("Similar") || e.label.contains("Sonic"))
    );
    state.sources.sonic_disabled_libraries.clear();
    load_stations(&mut state);
    assert!(
        state.station_nav.columns[0]
            .stations()
            .iter()
            .any(|s| s.key == "nav-radio/sonic")
    );
}

#[test]
fn settings_checkbox_uses_the_highlighted_library_and_is_not_on_accounts_or_folders() {
    let (mut state, _) = nav_state(None);
    state.view = View::Settings;
    state.settings_state.section = SettingsSection::Libraries;
    state.settings_state.focus = SettingsFocus::Content;
    let choice = presa::app::sources::choices(&state)[state.popups.library_picker_index].clone();
    presa::app::sources::options::open(choice, &mut state);
    if let Some(presa::app::sources::dialogs::Dialog::Library(options)) =
        state.popups.library_dialog_mut()
    {
        options.set_page(presa::app::sources::options::OptionsPage::Analysis);
    }
    let option_index = match state.popups.library_dialog() {
        Some(presa::app::sources::dialogs::Dialog::Library(options)) => options
            .items(&state)
            .iter()
            .position(|(action, _)| *action == presa::app::sources::options::OptionAction::Sonic)
            .unwrap(),
        _ => panic!("Expected library options"),
    };
    let mut terminal = Terminal::new(TestBackend::new(130, 35)).unwrap();
    let mut feedback = None;
    terminal
        .draw(|f| feedback = Some(presa::ui::render(f, &state)))
        .unwrap();
    state.hit_regions = feedback.unwrap().hit_regions;
    let rect = state.hit_regions.library_dialog[option_index];
    let click = mouse_input::handle_mouse(
        MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: rect.x,
            row: rect.y,
            modifiers: KeyModifiers::NONE,
        },
        &mut state,
    );
    assert!(matches!(
        click.as_slice(),
        [Action::Source(SourceAction::ToggleSonic(
            LibraryChoice::Navidrome { .. }
        ))]
    ));
    state.popups.set_library_dialog(None);
    let keys = key_input::handle_key(
        KeyEvent::new(KeyCode::Char('i'), KeyModifiers::NONE),
        &mut state,
        &Config::default(),
    );
    assert!(matches!(
        keys.as_slice(),
        [Action::Source(SourceAction::ToggleSonic(_))]
    ));
    state.popups.library_picker_index = presa::app::sources::choices(&state).len() - 1;
    terminal
        .draw(|f| {
            assert!(
                presa::ui::render(f, &state)
                    .hit_regions
                    .library_dialog
                    .is_empty()
            )
        })
        .unwrap();
    let folder = LibraryChoice::Folder(presa::library::FolderSource {
        id: "folder".into(),
        name: "Folder".into(),
        location: presa::library::FolderLocation::Local {
            path: "/fixture".into(),
        },
    });
    assert!(sonic::choice_key(&folder, &state).is_none());
    state.sources.active = ActiveSource::Folder("folder".into());
    assert!(!sonic::enabled(&state));
}

#[tokio::test]
async fn disabling_cancels_work_without_stopping_current_music() {
    let (mut state, choice) = nav_state(None);
    let track = presa::library::models::Track {
        rating_key: "current".into(),
        ..Default::default()
    };
    state.queue.tracks = vec![track];
    state.queue.index = Some(0);
    let task = tokio::spawn(std::future::pending::<()>());
    state
        .sources
        .nav_tasks
        .insert("remix", (1, presa::app::tasks::TaskLease::new(&task)));
    let epoch = state.radio_generation;
    disable(&mut state, &choice);
    sonic::cancel_pending(&mut state);
    assert!(task.await.unwrap_err().is_cancelled());
    assert_ne!(state.radio_generation, epoch);
    assert_eq!(state.current_track().unwrap().rating_key, "current");
    // A queue undo may restore an old sonic station after the preference changed.
    state.radio.tracks = state.queue.tracks.clone();
    state.radio.track_index = Some(0);
    state.radio.active_station = Some(presa::app::state::ActiveStation {
        source: presa::library::models::RadioSource::Station("nav-radio/sonic".into()),
        title: "Sonic Mix".into(),
    });
    state.playback_mode = presa::app::state::PlaybackMode::Radio;
    assert!(sonic::radio_blocked(&state));
    sonic::reconcile(&mut state);
    assert_eq!(state.playback_mode, presa::app::state::PlaybackMode::Queue);
    assert_eq!(state.current_track().unwrap().rating_key, "current");
}

#[tokio::test]
async fn journey_preview_preserves_queue_until_play_and_cancel_rejects_completion() {
    use presa::app::{action::SettingsAction, dispatch::dispatch_action, state::JourneyStage};
    use presa::library::models::Track;
    for desktop in [false, true] {
        let (mut state, _) = nav_state(None);
        state.desktop_frontend = desktop;
        let mut audio = presa::audio::AudioPlayer::new_without_audio();
        let mut config = Config::default();
        let (tx, _rx) = tokio::sync::mpsc::channel(32);
        let original = Track {
            rating_key: "original".into(),
            ..Default::default()
        };
        state.queue.tracks = vec![original.clone()];
        dispatch_action(
            SearchAction::OpenAdventureLauncher.into(),
            &mut state,
            &mut audio,
            &mut config,
            &tx,
        )
        .await
        .unwrap();
        state.popups.adventure_launcher_mut().unwrap().stage =
            JourneyStage::Generating { request_id: 10 };
        let tracks: Vec<_> = ["A", "B", "C"]
            .into_iter()
            .map(|artist| Track {
                rating_key: artist.into(),
                title: artist.into(),
                grandparent_title: Some(artist.into()),
                ..Default::default()
            })
            .collect();
        dispatch_action(
            SettingsAction::AdventureGenerated {
                request_id: 9,
                result: Ok(tracks.clone()),
            }
            .into(),
            &mut state,
            &mut audio,
            &mut config,
            &tx,
        )
        .await
        .unwrap();
        assert!(matches!(
            state.popups.adventure_launcher().unwrap().stage,
            JourneyStage::Generating { request_id: 10 }
        ));
        dispatch_action(
            SettingsAction::AdventureGenerated {
                request_id: 10,
                result: Ok(tracks.clone()),
            }
            .into(),
            &mut state,
            &mut audio,
            &mut config,
            &tx,
        )
        .await
        .unwrap();
        assert!(matches!(
            state.popups.adventure_launcher().unwrap().stage,
            JourneyStage::Ready(_)
        ));
        assert_eq!(state.queue.tracks[0].rating_key, "original");
        dispatch_action(
            SearchAction::AdventureLauncherPlay.into(),
            &mut state,
            &mut audio,
            &mut config,
            &tx,
        )
        .await
        .unwrap();
        assert!(state.popups.adventure_launcher().is_none());
        assert_eq!(state.queue.tracks.len(), 3);
        assert_eq!(state.queue.tracks[0].rating_key, "A");
        dispatch_action(
            SearchAction::OpenAdventureLauncher.into(),
            &mut state,
            &mut audio,
            &mut config,
            &tx,
        )
        .await
        .unwrap();
        let request_id = 11;
        state.popups.adventure_launcher_mut().unwrap().stage =
            JourneyStage::Generating { request_id };
        dispatch_action(
            SearchAction::CloseAdventureLauncher.into(),
            &mut state,
            &mut audio,
            &mut config,
            &tx,
        )
        .await
        .unwrap();
        dispatch_action(
            SettingsAction::AdventureGenerated {
                request_id,
                result: Ok(tracks.into_iter().rev().collect()),
            }
            .into(),
            &mut state,
            &mut audio,
            &mut config,
            &tx,
        )
        .await
        .unwrap();
        assert!(state.popups.adventure_launcher().is_none());
        assert_eq!(state.queue.tracks.len(), 3);
        assert_eq!(state.queue.tracks[0].rating_key, "A");
    }
}

#[tokio::test]
async fn artist_radio_is_one_explicit_chooser_without_automatic_playback() {
    let (mut state, _) = nav_state(None);
    state.library.artists = std::sync::Arc::new(
        (0..75)
            .map(|index| presa::library::models::Artist {
                rating_key: format!("artist-{index}"),
                title: format!("Artist {index}"),
                ..Default::default()
            })
            .collect(),
    );
    let mut audio = presa::audio::AudioPlayer::new_without_audio();
    let mut config = Config::default();
    let (tx, _rx) = tokio::sync::mpsc::channel(32);
    presa::app::dispatch::dispatch_action(
        SearchAction::OpenArtistRadioPicker.into(),
        &mut state,
        &mut audio,
        &mut config,
        &tx,
    )
    .await
    .unwrap();
    assert_eq!(
        state
            .popups
            .artist_radio_picker()
            .unwrap()
            .filtered_artists
            .len(),
        50
    );
    for index in 0..12 {
        state.popups.artist_radio_picker_mut().unwrap().item_index = index;
        presa::app::dispatch::dispatch_action(
            SearchAction::ArtistRadioPickerToggleArtist.into(),
            &mut state,
            &mut audio,
            &mut config,
            &tx,
        )
        .await
        .unwrap();
    }
    assert_eq!(
        state
            .popups
            .artist_radio_picker()
            .unwrap()
            .selected_artists
            .len(),
        12
    );
    assert!(state.station_starting.is_none());
    assert!(state.radio_task.is_none());
    assert!(state.queue.tracks.is_empty());
    state.popups.artist_radio_picker_mut().unwrap().item_index = 0;
    presa::app::dispatch::dispatch_action(
        SearchAction::ArtistRadioPickerToggleArtist.into(),
        &mut state,
        &mut audio,
        &mut config,
        &tx,
    )
    .await
    .unwrap();
    assert_eq!(
        state
            .popups
            .artist_radio_picker()
            .unwrap()
            .selected_artists
            .len(),
        11
    );
    let press = |state: &mut presa::app::AppState, code| {
        use crossterm::event::{KeyEvent, KeyModifiers};
        presa::app::handlers::key_input::handle_key(
            KeyEvent::new(code, KeyModifiers::NONE),
            state,
            &config,
        )
    };
    use crossterm::event::KeyCode;
    assert!(press(&mut state, KeyCode::Right).is_empty());
    assert!(matches!(
        press(&mut state, KeyCode::Enter).as_slice(),
        [presa::app::Action::Search(
            SearchAction::ArtistRadioPickerLaunch
        )]
    ));
}

#[tokio::test]
async fn endpoint_search_edits_invalidate_only_the_edited_selection_without_playing() {
    use presa::app::state::AdventureStep;
    let (mut state, _) = nav_state(None);
    let mut config = Config::default();
    let mut audio = presa::audio::AudioPlayer::new_without_audio();
    let (tx, _rx) = tokio::sync::mpsc::channel(32);
    presa::app::dispatch::dispatch_action(
        SearchAction::OpenAdventureLauncher.into(),
        &mut state,
        &mut audio,
        &mut config,
        &tx,
    )
    .await
    .unwrap();
    let start = presa::library::models::Track {
        rating_key: "start".into(),
        title: "Start".into(),
        ..Default::default()
    };
    let end = presa::library::models::Track {
        rating_key: "end".into(),
        title: "End".into(),
        ..Default::default()
    };
    let launcher = state.popups.adventure_launcher_mut().unwrap();
    launcher.start_track = Some(start);
    launcher.end_track = Some(end);
    presa::app::dispatch::dispatch_action(
        SearchAction::AdventureLauncherSetEndpointQuery {
            step: AdventureStep::FindEndTrack,
            query: "New endpoint".into(),
        }
        .into(),
        &mut state,
        &mut audio,
        &mut config,
        &tx,
    )
    .await
    .unwrap();
    let launcher = state.popups.adventure_launcher().unwrap();
    assert!(launcher.start_track.is_some());
    assert!(launcher.end_track.is_none());
    assert_eq!(launcher.query, "New endpoint");
    assert!(matches!(
        launcher.stage,
        presa::app::state::JourneyStage::Choosing
    ));
    assert!(state.queue.tracks.is_empty());
}
