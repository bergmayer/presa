mod common;
use crossterm::event::{KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use presa::app::{
    AppState,
    handlers::mouse_input,
    state::{BrowseColumn, BrowseItem, Focus},
};
use ratatui::{Terminal, backend::TestBackend};

fn fixture() -> AppState {
    let mut state = AppState::new();
    state.focus = Focus::Right;
    state.category_column_focused = false;
    let albums = BrowseColumn::new(
        "albums — An artist with a very long name that must not overlap the controls",
        vec![BrowseItem::Album {
            key: "album".into(),
            title: "Album".into(),
            artist: "Artist".into(),
            year: None,
            thumb: None,
            is_placeholder: false,
        }],
    );
    state.artist_nav.columns = vec![
        BrowseColumn::new(
            "artists",
            vec![BrowseItem::Artist {
                key: "artist".into(),
                title: "Artist".into(),
                thumb: None,
                is_placeholder: false,
            }],
        ),
        albums,
    ];
    state.artist_nav.focused_column = 1;
    state
}
fn open_options(state: &mut AppState, actions: Vec<presa::app::Action>) {
    use presa::app::{Action, action::SearchAction, handlers::dispatch_search};
    assert!(matches!(
        actions.as_slice(),
        [Action::Search(SearchAction::OpenSortPopup)]
    ));
    let (tx, _rx) = tokio::sync::mpsc::channel(4);
    dispatch_search::dispatch(&tx, SearchAction::OpenSortPopup, state).unwrap();
    assert!(!state.palette.open);
}
#[test]
fn view_options_header_targets_clicked_column_without_sorting_or_playing() {
    let mut state = fixture();

    state.terminal_width = 120;
    state.terminal_height = 40;
    let mut terminal = Terminal::new(TestBackend::new(120, 40)).unwrap();
    terminal
        .draw(|frame| state.apply_render_feedback(presa::ui::render(frame, &state)))
        .unwrap();
    let regions = state.hit_regions.miller_columns.clone().unwrap();
    for region in &regions.columns {
        let button = region
            .view_options
            .expect("artist and album options available");
        assert_eq!(
            terminal.backend().buffer()[(button.x, button.y)].symbol(),
            "≡"
        );
        assert!(region.close_x.is_none_or(|r| r.x > button.x));
        let actions = mouse_input::handle_mouse(
            MouseEvent {
                kind: MouseEventKind::Down(MouseButton::Left),
                column: button.x,
                row: button.y,
                modifiers: KeyModifiers::NONE,
            },
            &mut state,
        );
        open_options(&mut state, actions);
        assert_eq!(state.popups.sort().unwrap().column_idx, region.col_idx);
        assert_eq!(state.artist_nav.focused_column, region.col_idx);
        assert_eq!(state.artist_nav.columns.len(), 2);
        assert!(state.queue.tracks.is_empty());
        state.popups.set_sort(None);
    }
}

#[test]
fn view_options_shortcuts_open_the_album_layout_choices() {
    use crossterm::event::{KeyCode, KeyEvent};
    use presa::app::{
        Action, action::SettingsAction, handlers::key_input, state::SortPopupOption, view_options,
    };
    let mut state = fixture();
    for (code, modifiers) in [
        (KeyCode::F(6), KeyModifiers::NONE),
        (KeyCode::Char('v'), KeyModifiers::CONTROL),
    ] {
        let actions = key_input::handle_key(
            KeyEvent::new(code, modifiers),
            &mut state,
            &Default::default(),
        );
        open_options(&mut state, actions);
        let popup = state.popups.sort().unwrap();
        assert_eq!(popup.column_idx, 1);
        let choices = view_options::choices(&state, popup);
        assert!(
            choices
                .iter()
                .any(|c| c.id == SortPopupOption::AlbumGrid && c.checked)
        );
        let list = choices
            .iter()
            .position(|c| c.id == SortPopupOption::AlbumList && !c.checked)
            .unwrap();
        state.popups.sort_mut().unwrap().selected_index = list;
        let actions = key_input::handle_key(
            KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE),
            &mut state,
            &Default::default(),
        );
        assert!(matches!(
            actions.as_slice(),
            [Action::Settings(SettingsAction::SetAlbumGrid(false))]
        ));
        state.popups.set_sort(None);
    }
}

#[test]
fn options_eligibility_matches_tracks_and_non_sortable_columns() {
    use presa::app::state::SortColumnType;
    let mut state = fixture();
    state.artist_nav.columns = vec![BrowseColumn::new(
        "genres",
        vec![BrowseItem::Genre {
            key: "g".into(),
            title: "Genre".into(),
        }],
    )];
    assert!(state.column_options_type(0).is_none());
    state.artist_nav.columns[0] = BrowseColumn::new("empty", vec![]);
    assert!(state.column_options_type(0).is_none());
    state.artist_nav.columns[0] = BrowseColumn::new_with_tracks(
        "tracks",
        vec![BrowseItem::Track {
            download_id: None,
            key: "track".into(),
            title: "Track".into(),
            artist_name: Some("Artist".into()),
            album_name: Some("Album".into()),
            year: None,
            duration_ms: 60_000,
            track_number: Some(1),
        }],
        vec![presa::library::models::Track {
            rating_key: "track".into(),
            title: "Track".into(),
            ..Default::default()
        }],
    );
    assert!(matches!(
        state.column_options_type(0),
        Some(SortColumnType::Track | SortColumnType::AllTracks)
    ));
}

#[test]
fn album_track_header_omits_sort_control() {
    let mut state = fixture();
    let tracks: Vec<_> = ["First", "Second"]
        .into_iter()
        .map(|title| presa::library::models::Track {
            rating_key: title.into(),
            title: title.into(),
            ..Default::default()
        })
        .collect();
    let mut album =
        BrowseColumn::new_with_tracks("Album", BrowseItem::from_tracks(&tracks), tracks);
    album.play_all_row = Some(presa::app::state::PlayAllRow::Album {
        rating_key: "album".into(),
        title: "Album".into(),
    });
    state.artist_nav.columns = vec![album];
    state.artist_nav.focused_column = 0;
    state.terminal_width = 100;
    state.terminal_height = 30;
    Terminal::new(TestBackend::new(100, 30))
        .unwrap()
        .draw(|frame| state.apply_render_feedback(presa::ui::render(frame, &state)))
        .unwrap();
    let regions = state.hit_regions.miller_columns.unwrap();
    assert_eq!(regions.columns.len(), 1);
    assert!(regions.columns[0].view_options.is_none());
}

#[test]
fn artist_mix_header_targets_the_artist_shown_in_that_column() {
    use presa::app::{
        Action, action::RadioAction, column_controls::ColumnControl, state::ArtistInfoDetails,
    };
    let mut state = fixture();
    state.sources.active = common::navidrome_state().sources.active;
    state.artist_nav.columns[1].artist_header = Some(ArtistInfoDetails {
        artist_key: "artist".into(),
        artist_name: "Artist".into(),
        request_id: 1,
        document: Default::default(),
        task: None,
        image_index: 0,
    });
    assert!(!presa::app::column_controls::controls(&state, 1).contains(&ColumnControl::ArtistMix));
    let albums: Vec<_> = (0..20)
        .map(|i| presa::library::models::Album {
            rating_key: format!("album-{i}"),
            parent_rating_key: Some(format!("artist-{i}")),
            ..Default::default()
        })
        .collect();
    let tracks: Vec<_> = albums
        .iter()
        .map(|album| presa::library::models::Track {
            rating_key: format!("track-{}", album.rating_key),
            parent_rating_key: Some(album.rating_key.clone()),
            ..Default::default()
        })
        .collect();
    state.library.radio_availability =
        presa::services::radio::Availability::build(&tracks, &albums).into();
    state.terminal_width = 120;
    state.terminal_height = 40;
    Terminal::new(TestBackend::new(120, 40))
        .unwrap()
        .draw(|frame| state.apply_render_feedback(presa::ui::render(frame, &state)))
        .unwrap();
    let column = &state.hit_regions.miller_columns.as_ref().unwrap().columns[1];
    let (button, _) = column
        .controls
        .iter()
        .find(|(_, control)| *control == ColumnControl::ArtistMix)
        .unwrap();
    assert_eq!(button.y, column.area.y);
    let actions = mouse_input::handle_mouse(
        MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: button.x,
            row: button.y,
            modifiers: KeyModifiers::NONE,
        },
        &mut state,
    );
    assert!(
        matches!(actions.as_slice(), [Action::Radio(RadioAction::StartArtistRadio { key, title })] if key == "artist" && title == "Artist")
    );
}
