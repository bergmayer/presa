//! Serialized application owner. GPUI never borrows mutable domain state.
use super::catalog::ControlTooltip as _;
use crate::app::{self, Action, AppState, action::SystemAction, state::PaletteCommandKind};
use std::sync::mpsc;
use tokio::sync::{mpsc as channel, watch};

/// The catalog cache is rebuilt only when its content or selection changes.
#[derive(Clone, Copy, PartialEq, Eq)]
enum ProjectionChange {
    Content,
    Selection,
    Playback,
}

#[derive(Clone, Default)]
pub struct Snapshot {
    pub activity_history: Option<std::sync::Arc<str>>,
    pub player_sync: app::player_sync::View,
    pub presentation: app::windowed_presentation::Presentation,
    pub presentation_anchors: Option<app::view_continuity::BrowseAnchors>,
    pub browse_category: Option<app::BrowseCategory>,
    #[cfg(target_os = "macos")]
    pub text_frame: Option<std::sync::Arc<crate::text_mode::PresentedFrame>>,
    pub singles_track_limit: u32,
    pub view_options: super::commands::ViewOptions,
    pub disabled_queue_menu_items: Vec<&'static str>,
    pub queue_tools: Vec<app::queue_controls::Definition>,
    pub queue_mode: String,
    pub queue_modes: Vec<app::queue_modes::Choice>,
    pub recent_commands: app::command_history::History,
    pub sidebar_cursor: Option<usize>,
    pub collapsed_sidebar_sections: Vec<String>,
    pub filter: app::state::ListFilterState,
    pub sidebar_options: Vec<super::preferences::SidebarOption>,
    pub status: String,
    pub download_notification: bool,
    pub retry_library: bool,
    pub error: Option<String>,
    pub loading: Option<String>,
    pub library_stations: Vec<crate::library::station::Station>,
    pub preferred_station: Option<String>,
    pub radio_commands: Vec<String>,
    pub menu_commands: Vec<super::menu_catalog::Command>,
    pub settings_request: u64,
    pub player_reveal_generation: u64,
    pub queue_open: bool,
    pub sheet_browser: bool,
    pub sheet_root_request: Option<u64>,
    pub showing_queue_history: bool,
    pub history_cursor: usize,
    pub listening_history: app::listening_history::History,
    pub sidebar_visible: Option<bool>,
    pub library_reveal_generation: u64,
    pub surface_request: u64,
    pub connection: Option<super::connection::Status>,
    pub settings_progress: Option<app::settings_transfer::Progress>,
    pub columns: Vec<super::browser::Column>,
    pub playback_queue: Option<super::browser::Column>,
    pub preview: Option<super::catalog::Preview>,
    pub details_focused: bool,
    pub sidebar: Vec<super::catalog::SidebarRow>,
    pub surface: Option<super::surface::Surface>,
    pub radio_browser: Option<super::surface::Surface>,
    pub workspace: Option<super::surface::Surface>,
    pub workspace_title: Option<String>,
    pub player: super::player_model::Player,
    pub preferences: Vec<super::preferences::Page>,
    pub theme: crate::app::theme::ThemeName,
    pub artwork_mode: app::state::ArtworkMode,
    pub ghost_artist: Option<String>,
    pub writable_playlists: std::collections::BTreeSet<String>,
    pub context_policy: crate::app::track_context::ContextPolicy,
    pub now_playing: String,
    pub generation: u64,
    pub transcode_kbps: u32,
    pub catalog_sync_dates: std::collections::HashMap<String, String>,
    pub sonic_enabled: std::collections::HashSet<String>,
    pub settings_caches: Vec<app::sources::cache::CacheLibrary>,
    pub active_library: Option<String>,
    pub libraries: Vec<app::sources::LibraryChoice>,
    pub analysis_connections: std::collections::HashMap<String, crate::audiomuse::Connection>,
    pub section: String,
    pub navigation_serial: u64,
    pub alphabet_scroll: Option<(usize, usize)>,
    pub view_reset_generation: u64,
    pub jump_head: Option<u64>,
    pub jump_restore: Option<u64>,
    pub player_navigation_serial: u64,
    pub navigation_origin: super::browser::Origin,
    pub playback_id: u64,
    pub volume: f32,
    pub muted: bool,
    pub seekable: bool,
    pub artwork: Option<std::sync::Arc<Vec<u8>>>,
    pub images: super::artwork::Images,
    pub art_generation: u64,
    pub focused_column: usize,
    pub item_summary: Option<String>,
    pub playing: bool,
    pub position_ms: u64,
    pub duration_ms: u64,
    pub artist: String,
}
impl Snapshot {
    fn refresh_library_settings(&mut self, state: &AppState) {
        self.active_library = state.active_library.clone();
        self.transcode_kbps = state.transcode_kbps;
        self.settings_caches = app::sources::cache::summaries(state);
        self.sonic_enabled.clear();
        self.catalog_sync_dates.clear();
        self.analysis_connections.clear();
        for choice in &self.libraries {
            let Some(key) = choice.artwork_key() else {
                continue;
            };
            let Some(analysis) = app::sources::sonic::choice_key(choice, state) else {
                continue;
            };
            self.catalog_sync_dates.insert(
                key.clone(),
                app::sources::cache::last_full_sync(state, &key),
            );
            if !state.sources.sonic_disabled_libraries.contains(&analysis) {
                self.sonic_enabled.insert(key.clone());
            }
            if let Some(connection) = state.sources.audiomuse.connections.get(&analysis) {
                self.analysis_connections.insert(key, connection.clone());
            }
        }
    }
    pub(super) fn album_page_column(&self) -> Option<usize> {
        self.preview
            .as_ref()
            .filter(|p| p.kind == super::catalog::PreviewKind::Album)?;
        self.columns
            .iter()
            .rposition(|column| column.album_info && !column.hidden)
    }

    pub(super) fn has_inspector(&self) -> bool {
        self.preview.is_some() && self.album_page_column().is_none()
    }

    pub(super) fn sheet_shows_inspector(&self) -> bool {
        self.has_inspector()
            && (self.details_focused
                || self
                    .columns
                    .get(self.focused_column)
                    .is_some_and(|column| column.metadata))
    }

    /// Refresh clock, meters and activity without rebuilding catalog or Settings models.
    fn refresh_playback(
        &mut self,
        state: &AppState,
        player: &mut super::player_model::Projection,
        connection: Option<&super::connection::Status>,
    ) -> bool {
        let previous = (
            self.playback_id,
            self.playing,
            self.position_ms,
            self.duration_ms,
            self.volume,
            self.muted,
            self.seekable,
            self.error.clone(),
            self.retry_library,
            self.status.clone(),
            self.loading.clone(),
        );
        let same_track = self.generation == state.library_generation
            && self.player.track.as_ref().map(|t| &t.rating_key)
                == state.current_track().map(|t| &t.rating_key);
        let similar = if same_track {
            self.player.similar.take()
        } else {
            None
        };
        self.player = super::player_model::project(state, player);
        self.player.similar = similar;
        self.playback_id = state.playback.request_id;
        self.playing = state.playback.status == app::PlayStatus::Playing;
        self.position_ms = state.playback.position_ms;
        self.duration_ms = state.playback.duration_ms;
        self.volume = if state.playback.muted {
            0.
        } else {
            state.playback.volume
        };
        self.muted = state.playback.muted;
        self.seekable = self.duration_ms > 0 && state.playback.status != app::PlayStatus::Stopped;
        self.error = state.notifications.last_error.clone();
        self.status = connection
            .and_then(|status| match &status.phase {
                app::settings_transfer::Progress::Failed(error) => Some(error.clone()),
                _ => None,
            })
            .or_else(|| self.error.clone())
            .or_else(|| state.current_notification().map(|n| n.message))
            .unwrap_or_default()
            .replace("Settings (F2)", "Settings (⌘,)");
        self.loading = app::activity::message(state).map(str::to_owned);
        self.retry_library = self.error.is_some()
            && connection.is_none_or(|status| {
                !matches!(status.phase, app::settings_transfer::Progress::Failed(_))
            })
            && state.notifications.error_target
                == Some(app::state::NotificationTarget::RefreshLibrary);
        self.download_notification = self.error.is_none()
            && if self.loading.is_some() {
                app::activity::target(state).is_some()
            } else {
                state
                    .current_notification()
                    .is_some_and(|n| n.target.is_some())
            };
        self.playing
            || self.player.active
            || state.desktop_player_visible
            || previous
                != (
                    self.playback_id,
                    self.playing,
                    self.position_ms,
                    self.duration_ms,
                    self.volume,
                    self.muted,
                    self.seekable,
                    self.error.clone(),
                    self.retry_library,
                    self.status.clone(),
                    self.loading.clone(),
                )
    }
}
pub enum Command {
    SettingsClosed,
    LibraryOption(String, app::sources::options::OptionAction),
    WindowedReady {
        identity: app::windowed_presentation::Identity,
        mode: app::launch::WindowedMode,
    },
    StageSettings(app::settings_transfer::Draft),
    ReadSettings(tokio::sync::oneshot::Sender<Option<app::settings_transfer::Draft>>),
    PresentationFeedback(app::view_continuity::BrowseAnchors),
    DisplayedWorkspace(app::windowed_presentation::Workspace),
    PresentationInput {
        identity: app::windowed_presentation::Identity,
        command: Box<Command>,
    },
    #[cfg(target_os = "macos")]
    TextViewport {
        identity: app::windowed_presentation::Identity,
        viewport: crate::text_mode::backend::Viewport,
    },
    #[cfg(target_os = "macos")]
    TextInput {
        identity: app::windowed_presentation::Identity,
        viewport_revision: Option<u64>,
        input: crate::text_mode::Input,
    },
    PresentationReady(app::windowed_presentation::Preparation),
    PresentationDeferred(app::windowed_presentation::Preparation),
    AlbumInfo {
        generation: u64,
        column: usize,
        identity: String,
    },
    SidebarOpen {
        generation: u64,
        index: usize,
    },
    CloseSurface(String),
    ExecutePalette {
        id: String,
        revision: u64,
        index: usize,
    },
    ToggleQueue,
    PlayerKey(crossterm::event::KeyEvent),
    SidebarGroup {
        generation: u64,
        title: String,
    },
    PreferStation(String),
    ToggleSidebarSection {
        generation: u64,
        title: String,
    },
    BrowseGenre {
        generation: u64,
        genre: String,
    },
    ToggleColumnFilter {
        generation: u64,
        column: usize,
        identity: String,
    },
    ColumnFilter {
        generation: u64,
        column: usize,
        identity: String,
        query: String,
    },
    QueueTool {
        generation: u64,
        tool: app::presentation::NpSidebarButton,
    },
    ColumnControl {
        generation: u64,
        column: usize,
        identity: String,
        revision: u64,
        control: usize,
        option: bool,
    },
    ArtistContext {
        target: super::browser::Target,
        biography: bool,
    },
    SidebarVisibility {
        generation: u64,
        section: app::state::SidebarSection,
        visible: bool,
    },
    OpenLibraryRoot {
        generation: u64,
        root: app::state::LibraryRoot,
    },
    LibraryRootVisibility {
        generation: u64,
        root: app::state::LibraryRoot,
        visible: bool,
    },
    ColumnOptions {
        generation: u64,
        column: usize,
        identity: String,
    },
    RadioByName(String),
    OpenPlaylist {
        generation: u64,
        key: String,
    },
    Viewport {
        generation: u64,
        column: usize,
        identity: String,
        rows: Vec<(usize, String)>,
    },
    QueueDrop {
        from: super::browser::Target,
        to: super::browser::Target,
        after: bool,
    },
    TrackContext {
        target: super::browser::Target,
        action: super::TrackMenuAction,
    },
    PlayerMode(usize),
    PlayerTool {
        open: bool,
    },
    ExitPlayer,
    Preference {
        generation: u64,
        setting: app::state::PresaSetting,
    },
    CoreKey(crossterm::event::KeyEvent),
    Catalog(String),
    RememberPalette(String),
    OpenPalette {
        query: String,
        player: bool,
    },
    Surface {
        id: String,
        revision: u64,
        operation: super::surface::Operation,
    },
    SurfaceEdit {
        id: String,
        field: usize,
        value: String,
    },
    GuardedActions {
        generation: u64,
        target: Option<super::browser::Target>,
        actions: Vec<Action>,
    },
    JumpLetter {
        keyboard: bool,
        generation: u64,
        column: usize,
        identity: String,
        letter: char,
        second: bool,
    },
    Action(Action),
    SaveConnection {
        owner: uuid::Uuid,
        draft: super::connection::Draft,
    },
    CancelConnection(uuid::Uuid),
    Seek {
        playback_id: u64,
        fraction: f32,
    },
    FocusDetails {
        generation: u64,
        navigation_serial: u64,
    },
    ClosePreview {
        generation: u64,
        navigation_serial: u64,
    },
    CloseColumn {
        generation: u64,
        column: usize,
        identity: String,
    },
    FocusColumn {
        generation: u64,
        column: usize,
        identity: String,
    },
    Palette(PaletteCommandKind),
    SeekRelative {
        playback_id: u64,
        delta_ms: i64,
    },
    Activate {
        following: bool,
    },
    Navigate {
        grid_columns: usize,
        column_delta: i8,
        row_delta: i8,
    },
    Select {
        target: super::browser::Target,
        mode: super::browser::Selection,
        origin: super::browser::Origin,
        intent: super::browser::Intent,
    },
}
/// Frontend endpoint stamped with its observed presentation identity.
#[derive(Clone)]
pub struct CommandPort {
    sender: channel::UnboundedSender<Command>,
    identity: std::sync::Arc<std::sync::atomic::AtomicU64>,
}
impl CommandPort {
    fn new(sender: channel::UnboundedSender<Command>, identity: u64) -> Self {
        Self {
            sender,
            identity: std::sync::Arc::new(std::sync::atomic::AtomicU64::new(identity)),
        }
    }
    pub fn observe(&self, identity: app::windowed_presentation::Identity) {
        self.identity
            .store(identity.0, std::sync::atomic::Ordering::Release);
    }
    fn stamp(&self, command: Command) -> Command {
        let identity = self.identity.load(std::sync::atomic::Ordering::Acquire);
        if identity == 0 || matches!(&command, Command::PresentationReady(_)) {
            return command;
        }
        #[cfg(target_os = "macos")]
        if matches!(
            &command,
            Command::TextViewport { .. } | Command::TextInput { .. }
        ) {
            return command;
        }
        Command::PresentationInput {
            identity: app::windowed_presentation::Identity(identity),
            command: Box::new(command),
        }
    }
    pub fn try_send(
        &self,
        command: Command,
    ) -> Result<(), Box<channel::error::SendError<Command>>> {
        self.sender.send(self.stamp(command)).map_err(|error| {
            tracing::error!("Desktop command receiver closed");
            Box::new(error)
        })
    }
}

/// Collapse consecutive viewport updates for the same column without crossing an input boundary.
async fn next_input(
    inbox: &mut channel::UnboundedReceiver<Command>,
    pending: &mut Option<Command>,
) -> Option<Command> {
    fn viewport(
        command: &Command,
    ) -> Option<(
        u64,
        usize,
        &str,
        Option<app::windowed_presentation::Identity>,
    )> {
        match command {
            Command::Viewport {
                generation,
                column,
                identity,
                ..
            } => Some((*generation, *column, identity, None)),
            Command::PresentationInput { identity, command } => viewport(command)
                .map(|(generation, column, key, _)| (generation, column, key, Some(*identity))),
            _ => None,
        }
    }
    let mut command = match pending.take() {
        Some(command) => command,
        None => inbox.recv().await?,
    };
    while let Some(owner) = viewport(&command) {
        let Ok(next) = inbox.try_recv() else { break };
        if viewport(&next) != Some(owner) {
            *pending = Some(next);
            break;
        }
        command = next;
    }
    Some(command)
}

pub struct Engine {
    pub commands: CommandPort,
    pub snapshot: watch::Receiver<Snapshot>,
    worker: Option<std::thread::JoinHandle<()>>,
}
impl Engine {
    #[cfg(all(test, feature = "desktop-tests"))]
    pub(super) fn fixture(
        snapshot: Snapshot,
    ) -> (
        Self,
        watch::Sender<Snapshot>,
        channel::UnboundedReceiver<Command>,
    ) {
        let (commands, receiver) = channel::unbounded_channel();
        let (updates, snapshot) = watch::channel(snapshot);
        (
            Self {
                commands: CommandPort::new(commands, 0),
                snapshot,
                worker: None,
            },
            updates,
            receiver,
        )
    }

    #[cfg(test)]
    pub fn start(no_audio: bool) -> anyhow::Result<Self> {
        Self::start_mode(no_audio, app::launch::Mode::Restore)
    }
    pub fn start_mode(no_audio: bool, requested: app::launch::Mode) -> anyhow::Result<Self> {
        if !cfg!(target_os = "macos")
            && requested == app::launch::Mode::Windowed(app::launch::WindowedMode::Text)
        {
            anyhow::bail!("Embedded Text Mode is available in the macOS application build");
        }
        let (commands, mut inbox) = channel::unbounded_channel();
        let actor_commands = commands.clone();
        let mut pending_input = None;
        let config = crate::config::load_config()?;
        let requested = match requested {
            app::launch::Mode::Restore if !cfg!(target_os = "macos") => {
                app::launch::WindowedMode::Gui
            }
            app::launch::Mode::Restore => config.ui.last_windowed_mode,
            app::launch::Mode::Windowed(mode) => mode,
            app::launch::Mode::Terminal => {
                anyhow::bail!("External terminal mode does not initialize a desktop engine")
            }
        };
        let (updates, snapshot) = watch::channel(Snapshot {
            theme: crate::app::theme::ThemeName::from_config(&config.ui.theme),
            ..Default::default()
        });
        let (ready, initialized) = mpsc::sync_channel(1);
        let worker = std::thread::Builder::new().name("presa-engine".into()).spawn(move || {
            let result = (|| -> anyhow::Result<()> {
                let runtime = tokio::runtime::Runtime::new()?;
                let result = runtime.block_on(async {
                    let mut live = app::runtime::Session::open(config, if no_audio {app::runtime::AudioMode::Silent} else {app::runtime::AudioMode::Native}).await?;
                    let tasks = live.task_context();
                    let result = tasks.run(async {
                        live.initialize().await?;
                        live.state.windowed_presentation=app::windowed_presentation::Presentation::windowed();
                        if requested==app::launch::WindowedMode::Text {live.state.windowed_presentation.request(requested);}
                        let state = &mut live.state;
                        let audio = &mut live.audio;
                        let config = &mut live.config;
                        let events = live.events.clone();
                        let completions = &mut live.completions;
                        let clock = &mut live.clock;
                        let _ = ready.send(Ok(()));
                        let mut art_cache=super::artwork::Cache::default();

                        let mut player_projection=super::player_model::Projection::default();
                        let mut inspection=super::navigation::Inspection::default();
                        let mut cached_columns=vec![];
                        let mut presentation=super::navigation::Presentation::default();
                        let mut cached_preview=None;
                        let mut cached_queue=None;
                        let mut changes=ProjectionChange::Content;
                        state.desktop_frontend=true;
                        let mut connection = None;
                        let mut main_view=state.view;let mut settings_request=0u64;let mut settings_open=false;
                        let mut player_reveal_generation=0u64;let mut library_reveal_generation=0u64;
                        let mut similar_window=false;
                        let mut sheet_root_request=None;let mut sheet_browser=false;let mut queue_open=false;
                        let mut surface_request=0u64;let mut surface_epoch=0u64;let mut previous_surface=None;

                        let mut sidebar_cursor=None;
                        let mut sidebar_group:Option<(u64,String,usize)>=None;
                        let mut navigation_serial=0;let mut player_navigation_serial=0u64;
                        let mut navigation_origin=super::browser::Origin::Pointer;
                        let mut source_generation=state.library_generation;
                        let mut radio_was_visible=false;
                        let mut desktop_focus: Option<(u64, app::BrowseCategory, usize)> = None;
                        #[cfg(target_os="macos")]
                        let mut text_session=super::text_session::TextSession::default();
                        let mut text_timer=tokio::time::interval(std::time::Duration::from_millis(16));
                        text_timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
                        let mut timer = tokio::time::interval(std::time::Duration::from_millis(100));
                        loop {
                            let graphical=state.windowed_presentation.active()!=Some(app::launch::WindowedMode::Text);
                            #[cfg(target_os="macos")]
                            let text_continuous=text_session.continuous(state);
                            #[cfg(not(target_os="macos"))]
                            let text_continuous=false;
                            if !graphical {sheet_browser=false;}
                            if graphical && matches!(state.view,app::View::Queue|app::View::NowPlaying) {state.view=app::View::Browse;}
                            if graphical && queue_open!=state.docked_queue.visible() {queue_open=state.docked_queue.visible();}
                            if graphical && changes!=ProjectionChange::Playback {let mosaics=crate::app::artwork_mosaic::requests(state);if !mosaics.is_empty() {app::dispatch::dispatch_action(SystemAction::LoadAlbumArt(mosaics).into(),state,audio,config,&events).await?;}}
                            if source_generation!=state.library_generation {
                                state.desktop_library_root=app::state::LibraryRoot::Artists;source_generation=state.library_generation;sidebar_cursor=None;sidebar_group=None;
                            }
                            if state.active_library.is_some() && state.station_nav.columns.is_empty() && !state.station_nav.loading {
                                app::dispatch::dispatch_action(app::action::BrowseAction::LoadStations.into(), state, audio, config, &events).await?;
                            }
                            let radio_visible=super::radio::visible(state);
                            if radio_was_visible && !radio_visible {
                                state.sources.nav_tasks.remove("station-children");
                                state.station_navigation_generation=state.station_navigation_generation.wrapping_add(1);
                                state.station_nav.loading=false;
                            }
                            radio_was_visible=radio_visible;
                            let mut active_surface=updates.borrow().surface.clone();
                            app::sources::navidrome::commands::reconcile_visible_favorites(state, &events, true);
                            if graphical && changes!=ProjectionChange::Playback {
                            if state.view==app::View::Settings {settings_request=settings_request.wrapping_add(1);state.view=main_view;}else {main_view=state.view;}
                            if let Some((generation, category, column)) = desktop_focus {
                                if generation == state.library_generation && category == state.browse_category {
                                    if category == app::BrowseCategory::Folders {
                                        if let Some(nav) = state.folder_state.as_mut() { nav.focused_column = column.min(nav.columns.len().saturating_sub(1)); }
                                    } else if let Some(nav) = state.browse_nav_mut() { nav.focused_column = column.min(nav.columns.len().saturating_sub(1)); }
                                } else { desktop_focus = None; }
                            }
                            if !matches!(state.desktop_library_root,app::state::LibraryRoot::Mp3Players|app::state::LibraryRoot::Downloads|app::state::LibraryRoot::Artists|app::state::LibraryRoot::Singles|app::state::LibraryRoot::Radio|app::state::LibraryRoot::Journey|app::state::LibraryRoot::DescribeMusic) && state.artist_nav.columns.first().and_then(|c|c.selected_item()).is_some_and(|item|!matches!(item,app::state::BrowseItem::AllArtists)) {state.desktop_library_root=app::state::LibraryRoot::Artists;}
                            if let Some(nav)=state.browse_nav_mut() {
                                for column in &mut nav.columns {if column.has_album_details() && column.header_selection==app::state::ColumnHeaderSelection::Play {column.header_selection=app::state::ColumnHeaderSelection::AlbumDetails;}}
                            }
                            if super::browser::first_content_column(state)==1
                                && let Some(nav)=state.browse_nav_mut()&& nav.columns.len()>1 && nav.focused_column==0 {nav.focused_column=1;}
                            if inspection.pending_column().is_none() && !matches!(state.artwork.navigation,app::state::ArtworkNavigation::Moving{..}) {
                                let request=super::artwork::request(state).map(|(key,thumb)|(state.library_generation,state.artwork.grid_generation,key,thumb));
                                if let Some((_,_,key,thumb))=&request
                                    && !state.artwork.grid_cache.contains_key(key) && !state.artwork.grid_pending.contains(key) && !state.sources.nav_tasks.contains_key("art-grid") {
                                        app::dispatch::dispatch_action(SystemAction::LoadAlbumArt(vec![(key.clone(),thumb.clone())]).into(),state,audio,config,&events).await?;
                                    }
                            }
                            if (!similar_window || state.current_track().is_none_or(|t| state.track_pane_similar.contains_key(&t.rating_key))) && inspection.pending_column().is_none() && state.view==app::View::Browse && app::sources::sonic::enabled(state)
                                && let Some((seed,_))=super::catalog::similar_seed(state)
                                    && !state.track_pane_similar.contains_key(&seed.rating_key) && !state.track_pane_similar_loading.contains(&seed.rating_key) {
                                        app::dispatch::dispatch_action(app::action::DataAction::LoadTrackPaneSimilar{rating_key:seed.rating_key}.into(),state,audio,config,&events).await?;
                                    }
                            if similar_window && app::sources::navidrome::recommendations::available(state) && !state.downloads.is_offline()
                                && let Some(seed)=state.current_track() && !state.track_pane_similar.contains_key(&seed.rating_key) && !state.track_pane_similar_loading.contains(&seed.rating_key) {
                                app::dispatch::dispatch_action(app::action::DataAction::LoadTrackPaneSimilar{rating_key:seed.rating_key.clone()}.into(),state,audio,config,&events).await?;
                            }
                            super::connection::refresh(state, &mut connection);
                            app::settings_transfer::refresh_parked(state);
                            active_surface=if (state.staged_settings.is_some() || connection.as_ref().is_some_and(|s:&super::connection::Status|!matches!(s.phase,app::settings_transfer::Progress::Saved))) && matches!(state.popups.library_dialog(),Some(app::sources::dialogs::Dialog::Navidrome(_) | app::sources::dialogs::Dialog::Webdav(_) | app::sources::dialogs::Dialog::Local(_))) {None}else{super::surface::project(state).filter(|model|model.palette || !super::workspace::owns(state))};
                            let base=active_surface.as_ref().map(|s|s.id.clone());
                            if base!=previous_surface {surface_epoch=surface_epoch.wrapping_add(1);previous_surface=base;}
                            if let Some(model)=active_surface.as_mut(){model.id.push_str(&format!(":{surface_epoch}"));}
                            if changes!=ProjectionChange::Playback {
                                if changes!=ProjectionChange::Selection || !super::browser::refresh_selection(state,&mut cached_columns) {cached_columns=super::browser::columns(state);}
                                cached_queue=Some(super::browser::queue(state));
                            }
                            inspection.settle(state);
                            if changes!=ProjectionChange::Playback && inspection.pending_column().is_none() {
                                cached_preview=super::catalog::preview(state);
                            }
                            let fresh = super::navigation::Presentation {
                                columns: cached_columns.clone(),
                                preview: if inspection.pending_column().is_none() {cached_preview.clone()} else {None},
                                artwork: if inspection.pending_column().is_none() {super::artwork::preview(state)} else {None},
                            };
                            presentation=inspection.project(fresh);
                            let mut next = Snapshot {
                                activity_history:state.settings_state.activity_history.clone(),
                                player_sync:app::player_sync::project(state),
                                presentation:state.windowed_presentation.clone(),presentation_anchors:state.presentation_anchors.clone(),browse_category:Some(state.browse_category),
                                #[cfg(target_os="macos")]
                                text_frame:text_session.frame(),
                                workspace:sidebar_group.as_ref().filter(|(generation,_,_)|*generation==state.library_generation).and_then(|(_,title,selected)|super::surface::sidebar_group(state,title,*selected)).or_else(||super::workspace::project(state)),
                                workspace_title:sidebar_group.as_ref().filter(|(generation,_,_)|*generation==state.library_generation).map(|(_,title,_)|title.clone()).or_else(||super::workspace::title(state).map(str::to_owned)),
                                radio_browser: (sidebar_group.is_none() && super::radio::visible(state)).then(||super::surface::radio_surface(state)),
                                details_focused:state.track_pane_focused,
                                singles_track_limit:state.singles_track_limit,
                                recent_commands:state.palette.history.clone(),
                                menu_commands:super::menu_catalog::catalog(Some(state)),
                                sidebar_cursor,
                                collapsed_sidebar_sections:state.desktop_collapsed_sections.clone(),
                                filter: if state.list_filter.category == state.browse_category {state.list_filter.clone()} else {Default::default()},
                                connection: connection.clone(),settings_progress:state.staged_settings.as_ref().map(|draft|draft.progress.clone()),
                                sidebar_options: super::preferences::sidebar_options(state),
                                settings_request, player_reveal_generation, library_reveal_generation, sheet_browser, sheet_root_request, queue_open, sidebar_visible:Some(state.tui_sidebar_visible),
                                surface_request,
                                library_stations: state.station_nav.columns.first().map(|column| column.stations().to_vec()).unwrap_or_default(),
                                preferred_station: config.ui.library_radio_station.clone(),
                                radio_commands: app::command_palette::materialize_entries(state).into_iter().filter(|e|matches!(e.command,PaletteCommandKind::StopRadio|PaletteCommandKind::PlayStation(_)|PaletteCommandKind::BrowseStations{..}|PaletteCommandKind::StationsBack)).map(|e|e.label).collect(),
                                images:art_cache.project(state),art_generation:state.artwork.grid_generation,
                                playback_queue:cached_queue.clone(),showing_queue_history:state.docked_queue.history(),history_cursor:state.history_cursor,listening_history:state.listening_history.clone(),
                                preferences:super::preferences::project(state),
                                theme:state.theme,artwork_mode:state.artwork.mode,
                                view_options:super::commands::view_options(state),queue_tools:app::queue_controls::definitions(state),disabled_queue_menu_items:super::commands::disabled_queue_menu_items(state),queue_mode:app::queue_modes::label(state),queue_modes:app::queue_modes::choices(state),
                                writable_playlists:state.library.playlists.iter().filter(|p| !p.smart).map(|p|p.rating_key.clone()).collect(),
                                context_policy:crate::app::track_context::ContextPolicy::for_state(state),
                                preview:presentation.preview.clone(),
                                sidebar:super::catalog::sidebar(state),
                                surface:active_surface.clone(),
                                artwork:presentation.artwork.clone(),
                                view_reset_generation:state.view_reset_generation,
                                alphabet_scroll:state.scroll.browse,
                                navigation_serial,
                                ghost_artist:state.revealed_compilation_artist.clone().filter(|key|state.is_ghost_artist(key)),
                                jump_head:state.jump_history.head(),
                                jump_restore:state.jump_history.restored,
                                player_navigation_serial,
                                navigation_origin,
                                playback_id: state.playback.request_id,
                                section: match state.view { app::View::Queue => "Queue".into(), app::View::NowPlaying => "Now Playing".into(), _ => state.browse_category.display_label().into() },
                                focused_column: if matches!(state.view,app::View::Queue|app::View::NowPlaying) {0}else{state.browse_nav().map(|n| n.focused_column).or_else(|| state.folder_state.as_ref().map(|n| n.focused_column)).unwrap_or(0)},

                                item_summary: state.browse_item_summary(),
                                artist: state.current_track().and_then(|t| t.grandparent_title.clone()).unwrap_or_default(),
                                generation: state.library_generation,
                                libraries: app::sources::library_choices(state),
                                columns: presentation.columns.clone(),

                                now_playing: state.current_track().map(|t| t.title.clone()).unwrap_or_else(|| "Nothing playing".into()),
                                ..Default::default()
                            };
                            if settings_open {next.refresh_library_settings(state);}
                            next.refresh_playback(state, &mut player_projection, connection.as_ref());
                            next.player.similar = similar_window.then(||state.current_track().and_then(|t|state.track_pane_similar.get(&t.rating_key).map(|result|std::sync::Arc::new(result.as_ref().map(|tracks|app::details::recommendation_tracks(t,tracks,false).cloned().collect()).map_err(Clone::clone))))).flatten();
                            updates.send_replace(next);
                            } else if graphical {
                                let mut next = updates.borrow().clone();
                                if next.refresh_playback(state, &mut player_projection, connection.as_ref()) {
                                    updates.send_replace(next);
                                }
                            } else {
                                let status=state.current_notification().map(|notification|notification.message).unwrap_or_default();
                                let loading=app::activity::message(state).map(str::to_owned);
                                let current=updates.borrow();
                                let render=changes!=ProjectionChange::Playback || text_continuous || loading.is_some() || status!=current.status || state.notifications.last_error!=current.error;
                                drop(current);
                                if render {
                                #[cfg(target_os="macos")]
                                if let Err(error)=text_session.render(state) {state.set_status(format!("Text Mode renderer: {error}"));}
                                let mut next=updates.borrow().clone();
                                next.presentation=state.windowed_presentation.clone();next.presentation_anchors=state.presentation_anchors.clone();
                                #[cfg(target_os="macos")]
                                {next.text_frame=text_session.frame();}
                                next.view_reset_generation=state.view_reset_generation;
                                next.theme=state.theme;
                                next.generation=state.library_generation;
                                next.view_options=super::commands::view_options(state);
                                if changes!=ProjectionChange::Playback {next.preferences=super::preferences::project(state);next.libraries=app::sources::library_choices(state);if settings_open {next.refresh_library_settings(state);}next.queue_tools=app::queue_controls::definitions(state);next.disabled_queue_menu_items=super::commands::disabled_queue_menu_items(state);}
                                next.status=status;
                                next.loading=loading;
                                next.error=state.notifications.last_error.clone();
                                next.artwork_mode=state.artwork.mode;
                                next.refresh_playback(state, &mut player_projection, connection.as_ref());
                                updates.send_replace(next);
                                }
                            }
                            // Commands and completions may change lists or their selection.
                            // A passive playback tick only changes transport, meters and status.
                            changes=ProjectionChange::Content;let mut defer_inspection=false;
                            let mut actions = tokio::select! {
                                command = async {
                                    'receive: loop {
                                        let Some(mut command) = next_input(&mut inbox, &mut pending_input).await else {
                                            break None;
                                        };
                                        loop {
                                            match command {
                                                Command::Catalog(key) => {
                                                    let Some(command) = super::menu_catalog::resolve(
                                                        &key,
                                                        &super::menu_catalog::catalog(Some(state)),
                                                    ) else {
                                                        continue 'receive;
                                                    };
                                                    break 'receive Some(Command::Palette(command));
                                                }
                                                Command::PresentationInput { identity, command: input } => {
                                                    if !state.windowed_presentation.accepts(identity) {
                                                        continue 'receive;
                                                    }
                                                    command = *input;
                                                }
                                                other => break 'receive Some(other),
                                            }
                                        }
                                    }
                                } => {
                                    let command = if let Some(Command::SidebarOpen { generation, index }) = command {
                                        if generation != state.library_generation { continue; }
                                        let Some(destination) = super::sidebar::open_command(state,index) else { continue; };
                                        sheet_browser |= graphical && state.desktop_player_visible;
                                        sidebar_group = None;
                                        if super::workspace::owns(state) {
                                            for action in super::surface::cancel(state,config) {
                                                app::dispatch::dispatch_action(action,state,audio,config,&events).await?;
                                            }
                                        }
                                        if !matches!(destination, Command::ToggleSidebarSection { .. }) {
                                            if state.desktop_player_visible {
                                                state.windowed_presentation.set_workspace(app::windowed_presentation::Workspace::Library);
                                                state.desktop_player_visible=false;
                                                library_reveal_generation=library_reveal_generation.wrapping_add(1);
                                            }
                                            if app::player_sync::visible(state)
                                                && !matches!(destination, Command::OpenLibraryRoot { root: app::state::LibraryRoot::Mp3Players, .. })
                                            {
                                                state.desktop_library_root = app::state::LibraryRoot::Artists;
                                            }
                                            sidebar_cursor = None;
                                            desktop_focus = None;
                                            state.category_column_focused = false;
                                            state.focus = app::state::Focus::Right;
                                        }
                                        Some(destination)
                                    } else { command };
                                    match command {
                                    Some(Command::PresentationInput {..})=>vec![],
                                    Some(Command::LibraryOption(key,option))=>{
                                        app::sources::library_choices(state).into_iter().find(|choice|choice.artwork_key().as_ref()==Some(&key))
                                            .map(|choice|app::sources::options::apply(choice,option,state)).unwrap_or_default()
                                    },
                                    Some(Command::SettingsClosed)=>{settings_open=false;state.staged_settings=None;vec![]},
                                    Some(Command::WindowedReady {identity,mode})=>{
                                        if state.windowed_presentation.accepts(identity) && state.windowed_presentation.active()==Some(mode) && state.windowed_presentation.pending().is_none() && config.ui.last_windowed_mode!=mode {
                                            config.ui.last_windowed_mode=mode;
                                            vec![app::action::SettingsAction::SaveSettings.into()]
                                        }else{vec![]}
                                    },
                                    Some(Command::StageSettings(mut draft))=>{draft.retain_pending_request(state);state.staged_settings=Some(draft);vec![]},
                                    Some(Command::ReadSettings(reply))=>{settings_open=true;let _=reply.send(state.staged_settings.clone());vec![]},
                                    Some(Command::DisplayedWorkspace(workspace))=>{
                                        if state.windowed_presentation.active()==Some(app::launch::WindowedMode::Gui) {state.windowed_presentation.set_workspace(workspace);}
                                        vec![]
                                    },
                                    Some(Command::PresentationFeedback(anchors))=>{
                                        if anchors.generation==state.library_generation && anchors.category==state.browse_category {state.browse_viewport=Some(anchors.clone());state.presentation_anchors=Some(anchors);}
                                        vec![]
                                    },
                                    #[cfg(target_os="macos")]
                                    Some(Command::TextViewport {identity,viewport})=>text_session.viewport(identity,viewport,state,config,queue_open),
                                    #[cfg(target_os="macos")]
                                    Some(Command::TextInput {identity,viewport_revision,input})=>text_session.input(identity,viewport_revision,input,state,config,&events),
                                    Some(Command::PresentationDeferred(preparation))=>{
                                        if state.windowed_presentation.defer(preparation) {state.set_status("Close the native dialog or finish text composition to switch modes".into());}
                                        vec![]
                                    },
                                    Some(Command::PresentationReady(preparation))=>{
                                        if preparation.destination==app::launch::WindowedMode::Gui && state.windowed_presentation.commit(preparation) {
                                            state.staged_settings=app::settings_transfer::Draft::capture(state);
                                            if app::settings_transfer::Progress::from_dialog(state.popups.library_dialog()) != app::settings_transfer::Progress::Checking {state.popups.set_library_dialog(None);}
                                            let anchors=app::view_continuity::capture_terminal(state);
                                            if !anchors.columns.is_empty() {state.browse_viewport=Some(anchors);}
                                            state.presentation_anchors=state.browse_viewport.clone();
                                            state.desktop_frontend=true;
                                            connection=None;
                                            desktop_focus=None;
                                            sidebar_cursor=state.category_column_focused.then(||super::catalog::sidebar(state).iter().position(|row|row.active)).flatten();
                                            queue_open=state.docked_queue.visible();
                                            state.desktop_player_visible=state.windowed_presentation.workspace()==Some(app::windowed_presentation::Workspace::NowPlaying);
                                            if state.desktop_player_visible {player_reveal_generation=player_reveal_generation.wrapping_add(1);}else {library_reveal_generation=library_reveal_generation.wrapping_add(1);}
                                            if state.view==app::View::Settings {settings_request=settings_request.wrapping_add(1);}
                                            let content_view=if state.view==app::View::Settings {state.previous_view.unwrap_or(app::View::Browse)}else{state.view};
                                            state.view=state.windowed_presentation.project_view(app::launch::WindowedMode::Gui,content_view);
                                            config.ui.last_windowed_mode=app::launch::WindowedMode::Gui;
                                            #[cfg(target_os="macos")]
                                            text_session.suspend();
                                            vec![app::action::SettingsAction::SaveSettings.into()]
                                        }else{vec![]}
                                    },
                                    Some(Command::AlbumInfo {generation,column,identity})=>{
                                        if generation!=state.library_generation || super::browser::columns(state).get(column).is_none_or(|c|c.identity!=identity || !c.album_info) {continue;}
                                        sidebar_cursor=None;desktop_focus=Some((generation,state.browse_category,column));
                                        select_album_info(state,column);
                                        app::details::open_album_notes(state,column);
                                        vec![]
                                    },
                                    Some(Command::SidebarGroup{generation,title}) if title == "Radio" => {
                                        if generation == state.library_generation {
                                            sheet_browser |= graphical && state.desktop_player_visible;
                                            sidebar_group=None;
                                            let _ = actor_commands.send(Command::OpenLibraryRoot {generation, root: app::state::LibraryRoot::Radio});
                                        }
                                        vec![]
                                    },
                                    Some(Command::SidebarGroup{generation,title}) if title == "Playlists" => {
                                        if generation == state.library_generation {
                                            sheet_browser |= graphical && state.desktop_player_visible;
                                            sidebar_group=None;
                                            state.windowed_presentation.set_workspace(app::windowed_presentation::Workspace::Library);
                                            state.desktop_player_visible=false;
                                            state.desktop_player_fullscreen=app::state::DesktopFullscreenView::Closed;
                                            library_reveal_generation=library_reveal_generation.wrapping_add(1);
                                            vec![app::action::NavigationAction::set_category(app::BrowseCategory::Playlists).into()]
                                        } else {
                                            vec![]
                                        }
                                    },
                                    Some(Command::SidebarGroup{generation,title})=>{
                                        if generation==state.library_generation && super::surface::sidebar_group(state,&title,0).is_some() {
                                            sheet_browser |= graphical && state.desktop_player_visible;
                                            state.windowed_presentation.set_workspace(app::windowed_presentation::Workspace::Library);
                                            sidebar_cursor=super::catalog::sidebar(state).iter().position(|row|row.header && row.label==title);
                                            sidebar_group=Some((generation,title,0));
                                            if app::player_sync::visible(state) { state.desktop_library_root=app::state::LibraryRoot::Artists; }
                                            state.desktop_player_visible=false;state.desktop_player_fullscreen=app::state::DesktopFullscreenView::Closed;
                                            library_reveal_generation=library_reveal_generation.wrapping_add(1);
                                        }
                                        vec![]
                                    },
                                    Some(Command::SidebarOpen{..})=>unreachable!("sidebar destinations are resolved on receipt"),
                                    Some(Command::CloseSurface(id))=>{
                                        if sidebar_group.as_ref().and_then(|(_,title,selected)|super::surface::sidebar_group(state,title,*selected)).is_some_and(|model|model.id==id) {sidebar_group=None;sidebar_cursor=None;continue;}
                                        let actions=if super::workspace::project(state).is_some_and(|model|model.id==id) {super::surface::cancel(state,config)}else if super::radio::visible(state) && super::surface::radio_surface(state).id==id {
                                            super::surface::navigate(PaletteCommandKind::GotoLibrary,state,config)
                                        }
                                            else if active_surface.as_ref().is_some_and(|model| model.id==id) {super::surface::cancel(state,config)}else{vec![]};
                                        for action in actions {app::dispatch::dispatch_action(action,state,audio,config,&events).await?;}
                                        vec![]
                                    },
                                    Some(Command::OpenLibraryRoot{generation,root})=>{
                                        sidebar_cursor=None;
                                        if generation!=state.library_generation {continue;}
                                        if matches!(root,app::state::LibraryRoot::Journey|app::state::LibraryRoot::DescribeMusic) {
                                            library_reveal_generation=library_reveal_generation.wrapping_add(1);
                                            let actions=super::workspace::open(root,state,config);
                                            for action in actions {app::dispatch::dispatch_action(action,state,audio,config,&events).await?;}
                                            continue;
                                        }
                                        if root==app::state::LibraryRoot::Radio {
                                            library_reveal_generation=library_reveal_generation.wrapping_add(1);
                                            let _=actor_commands.send(Command::Palette(PaletteCommandKind::OpenRadioBrowser));
                                            continue;
                                        }
                                        if root != app::state::LibraryRoot::Mp3Players || state.sources.active.folder().is_none() {
                                            let actions=super::surface::navigate(PaletteCommandKind::GotoLibrary,state,config);
                                            for action in actions {app::dispatch::dispatch_action(action,state,audio,config,&events).await?;}
                                        }
                                        if root == app::state::LibraryRoot::Mp3Players {
                                            library_reveal_generation=library_reveal_generation.wrapping_add(1);
                                        }
                                        let actions=app::sidebar::open_root(root,state);
                                        let column=usize::from(!matches!(root,app::state::LibraryRoot::Downloads|app::state::LibraryRoot::Artists|app::state::LibraryRoot::Singles));desktop_focus=Some((generation,app::BrowseCategory::Library,column));
                                        navigation_serial+=1;navigation_origin=super::browser::Origin::Keyboard;
                                        actions
                                    },
                                    Some(Command::ToggleSidebarSection{generation,title})=>{
                                        if generation!=state.library_generation {continue;}
                                        app::dispatch::dispatch_action(app::action::SettingsAction::ToggleSidebarGroup(title.clone()).into(),state,audio,config,&events).await?;
                                        let rows=super::catalog::sidebar(state);
                                        if sidebar_cursor.is_some_and(|i|!super::sidebar::visible_rows(&rows,&state.desktop_collapsed_sections,!state.tui_sidebar_visible).contains(&i)) {sidebar_cursor=rows.iter().position(|r|r.header && r.label==title);}
                                        vec![]
                                    },
                                    Some(Command::SidebarVisibility{generation,section,visible})=>{
                                        if generation!=state.library_generation || !super::preferences::sidebar_options(state).iter().any(|option| option.target==super::preferences::SidebarTarget::Section(section)) {continue;}
                                        if section.hidden(state)==visible {vec![app::action::SettingsAction::ToggleSectionVisibility(section).into()]}else{vec![]}
                                    },
                                    Some(Command::LibraryRootVisibility{generation,root,visible})=>{
                                        if generation!=state.library_generation {continue;}
                                        vec![app::action::SettingsAction::SetLibraryRootVisible { root, visible }.into()]
                                    },
                                    Some(Command::ColumnOptions{generation,column,identity})=>{
                                        if generation!=state.library_generation || super::browser::columns(state).get(column).is_none_or(|c|c.identity!=identity){continue;}
                                        surface_request=surface_request.wrapping_add(1);
                                        surface_epoch=surface_epoch.wrapping_add(1);
                                        desktop_focus=Some((generation,state.browse_category,column));
                                        if let Some(nav)=state.browse_nav_mut(){nav.focused_column=column;}
                                        state.category_column_focused=false;state.focus=app::state::Focus::Right;
                                        vec![app::action::SearchAction::OpenSortPopup.into()]
                                    },
                                    Some(Command::OpenPlaylist {generation,key}) => {
                                        if generation!=state.library_generation {continue;}
                                        sidebar_cursor=None;
                                        inspection.cancel(state);
                                        let already_open=super::sidebar::playlist_is_open(state,&key);
                                        if !already_open {
                                            app::dispatch::dispatch_action(app::action::NavigationAction::set_category(app::BrowseCategory::Playlists).into(),state,audio,config,&events).await?;
                                        }
                                        if state.select_playlist(&key) {
                                            if !already_open {state.list_filter.deactivate();}
                                            state.focus=app::state::Focus::Right;state.category_column_focused=false;
                                            desktop_focus=Some((generation,app::BrowseCategory::Playlists,1));
                                            navigation_serial+=1;navigation_origin=super::browser::Origin::Keyboard;
                                            if already_open {vec![]}else{vec![app::action::MillerAction::LoadPlaylistTracksForMiller{playlist_key:key,replace_child:false}.into()]}
                                        }else{vec![]}
                                    },
                                    Some(Command::RadioByName(name)) => {
                                        app::command_palette::materialize_entries(state).into_iter().find(|e|e.label==name && (matches!(e.command,PaletteCommandKind::StopRadio|PaletteCommandKind::PlayStation(_)|PaletteCommandKind::BrowseStations{..}|PaletteCommandKind::StationsBack))).map(|e|super::surface::navigate(e.command,state,config)).unwrap_or_default()
                                    },
                                    Some(Command::Action(action)) => {
                                        if matches!(action,Action::Search(app::action::SearchAction::SelectFilteredItem)) && state.list_filter.active {
                                            desktop_focus=Some((state.library_generation,state.browse_category,state.list_filter.column));
                                        }
                                        vec![action]
                                    },
                                    Some(Command::Viewport {generation,column,identity,rows})=>{
                                        let mut actions=vec![];
                                        if generation==state.library_generation && super::browser::catalog_identity(state,column).as_ref()==Some(&identity)
                                            && let Some(c)=state.browse_nav().and_then(|n|n.columns.get(column)) {
                                                if c.artwork_visible {
                                                    let mut images=rows.iter().filter_map(|(index,key)|c.items.get(*index).filter(|item|item.key()==key).map(|item|(*index,item))).filter_map(|(index,item)|match item {
                                                        app::state::BrowseItem::Album {key,thumb:Some(thumb),..} | app::state::BrowseItem::Artist {key,thumb:Some(thumb),..} if !state.artwork.grid_cache.contains_key(key) && !state.artwork.grid_pending.contains(key)=>Some((key.clone(),thumb.clone())),
                                                        app::state::BrowseItem::Track {key,..} if !state.artwork.grid_cache.contains_key(key) && !state.artwork.grid_pending.contains(key)=>c.tracks.get(index).filter(|t|&t.rating_key==key).or_else(||state.library.track_lookup.by_key.get(key).and_then(|i|state.library.all_tracks.get(*i)).filter(|t|&t.rating_key==key)).or_else(||c.tracks.iter().find(|t|&t.rating_key==key)).and_then(|t|t.best_thumb().map(|thumb|(key.clone(),thumb.to_owned()))),_=>None
                                                    }).collect::<Vec<_>>();
                                                    if let Some(pair)=super::artwork::request(state).filter(|(key,_)|!state.artwork.grid_cache.contains_key(key)) {images.insert(0,pair);}
                                                    if !images.is_empty(){actions.push(SystemAction::LoadAlbumArt(images).into());}
                                                }
                                            }actions
                                    },
                                    Some(Command::QueueDrop {from,to,after})=>{
                                        if (from.column==super::browser::PLAYER_QUEUE || matches!(state.view,app::View::Queue|app::View::NowPlaying)) && super::browser::valid(state,&from) && super::browser::valid(state,&to) {
                                            vec![app::action::QueueAction::ReorderSelection {from:from.row,to:to.row+usize::from(after)}.into()]
                                        }else{vec![]}
                                    },
                                    Some(Command::BrowseGenre {generation,genre})=>{
                                        if generation!=state.library_generation {continue;}
                                        app::navigation_history::record(state);
                                        navigation_serial+=1;navigation_origin=super::browser::Origin::LibraryJump;
                                        library_reveal_generation=library_reveal_generation.wrapping_add(1);state.desktop_player_visible=false;state.desktop_player_fullscreen=app::state::DesktopFullscreenView::Closed;
                                        if generation!=state.library_generation {continue;}
                                        let key=state.library.album_genres.iter().find(|g|g.title==genre).map(|g|g.key.clone());
                                        if let Some(genre_key)=key {
                                            app::dispatch::dispatch_action(app::action::NavigationAction::set_category(app::BrowseCategory::AlbumGenres).into(),state,audio,config,&events).await?;
                                            if let Some(col)=state.tag_nav.columns.first_mut()&& let Some(index)=col.items.iter().position(|i|i.key()==genre_key){col.selected_index=index;}
                                            desktop_focus=None;
                                            vec![app::action::MillerAction::LoadGenreAlbumsForMiller{genre_key,replace_child:false}.into()]
                                        }else{state.set_status(format!("Genre {genre} is not in this library"));vec![]}
                                    },
                                    Some(Command::ToggleColumnFilter {generation,column,identity}) => {
                                        if generation!=state.library_generation || super::browser::columns(state).get(column).is_none_or(|c|c.identity!=identity){continue;}
                                        desktop_focus=Some((generation,state.browse_category,column));
                                        if let Some(nav)=state.browse_nav_mut(){nav.focused_column=column;}
                                        if let Some(nav)=state.folder_state.as_mut().filter(|_|state.browse_category==app::BrowseCategory::Folders){nav.focused_column=column;}
                                        state.category_column_focused=false;state.focus=app::state::Focus::Right;
                                        if !state.list_filter.active || state.list_filter.column!=column {
                                            vec![app::action::SearchAction::ActivateListFilter.into()]
                                        } else {vec![app::action::SearchAction::DeactivateListFilter.into()]}
                                    },
                                    Some(Command::ColumnFilter{generation,column,identity,query}) => {
                                        if generation!=state.library_generation || super::browser::columns(state).get(column).is_none_or(|c|c.identity!=identity){continue;}
                                        desktop_focus=Some((generation,state.browse_category,column));
                                        if let Some(nav)=state.browse_nav_mut(){nav.focused_column=column;}
                                        if let Some(nav)=state.folder_state.as_mut().filter(|_|state.browse_category==app::BrowseCategory::Folders){nav.focused_column=column;}
                                        state.category_column_focused=false;state.focus=app::state::Focus::Right;
                                        if state.list_filter.column!=column {state.list_filter.deactivate();}
                                        vec![app::action::SearchAction::SetListFilterQuery(query).into()]
                                    },
                                    Some(Command::QueueTool {generation,tool}) => {
                                        if generation != state.library_generation {continue;}
                                        app::queue_controls::activate(state,tool)
                                    },
                                    Some(Command::ColumnControl {generation,column,identity,revision,control,option}) => {
                                        if generation != state.library_generation {vec![]} else {
                                            super::browser::columns(state).get(column)
                                                .filter(|c| c.identity==identity && c.revision==revision)
                                                .and_then(|c| c.header_controls.get(control)).map(|c| c.actions_for(option)).unwrap_or_default()
                                        }
                                    },
                                    Some(Command::ArtistContext {target,biography}) => {
                                        if !super::browser::valid(state,&target) {vec![]} else {
                                            if let Some(nav)=state.browse_nav_mut() {
                                                nav.focused_column=target.column;
                                                let column=&mut nav.columns[target.column];
                                                column.selected_index=target.row;column.selected_set.clear();
                                            }
                                            state.track_pane_focused=false;state.category_column_focused=false;state.focus=app::state::Focus::Right;
                                            desktop_focus=Some((target.generation,state.browse_category,target.column));
                                            app::command_palette::run(if biography {PaletteCommandKind::ShowArtistBio} else {PaletteCommandKind::ArtistRadio},state)
                                        }
                                    },
                                    Some(Command::TrackContext {target,action})=>{
                                        if !super::browser::valid(state,&target){vec![]}else if let super::TrackMenuAction::RemoveSide { above } = action {
                                            if target.column == super::browser::PLAYER_QUEUE {
                                                vec![app::action::QueueAction::RemoveQueueSide { row: target.row, above }.into()]
                                            } else { vec![] }
                                        }else if let super::TrackMenuAction::Track(kind) = action {
                                            let track=super::browser::target_column(state,target.column).and_then(|c|c.tracks.get(target.row).cloned());
                                            if let Some(track)=track {
                                                select_target(state,&target,super::browser::Selection::Context,super::browser::Intent::Focus);
                                                if target.column!=super::browser::PLAYER_QUEUE {desktop_focus=Some((target.generation,state.browse_category,target.column));}
                                                if let Some(entry)=crate::app::track_context::track_context_entries(state,&track,false).into_iter().chain(crate::app::track_context::now_playing_context(crate::app::track_context::ContextPolicy::for_state(state),&track)).find(|e|e.kind==kind) {
                                                    if matches!(entry.kind,crate::app::track_context::ContextKind::AddToPlaylist) {select_target(state,&target,super::browser::Selection::Context,super::browser::Intent::AddTracksToPlaylist)} else if target.column==super::browser::PLAYER_QUEUE && matches!(entry.kind,crate::app::track_context::ContextKind::PlayTrack|crate::app::track_context::ContextKind::PlayTrackAndFollowing) {super::queue::play_at(state,target.row)}else{app::command_palette::run(PaletteCommandKind::FromTrackContext {kind:entry.kind,track:Box::new(track)},state)}
                                                }else{vec![]}
                                            }else{vec![]}
                                        } else { vec![] }
                                    },
                                    Some(Command::PreferStation(id)) => {
                                        config.ui.library_radio_station = Some(id);
                                        vec![app::action::SettingsAction::SaveSettings.into()]
                                    }
                                    Some(Command::ToggleQueue)=>vec![app::action::NavigationAction::ToggleQueuePanel.into()],
                                    Some(Command::PlayerKey(key))=>{player_navigation_serial=player_navigation_serial.wrapping_add(1);queue_key(state,key,config)},
                                    Some(Command::CoreKey(key))=>{
                                        desktop_focus=None;navigation_serial+=1;navigation_origin=super::browser::Origin::Keyboard;
                                        if key.modifiers.contains(crossterm::event::KeyModifiers::CONTROL) && key.code==crossterm::event::KeyCode::Char('l') {super::surface::navigate(PaletteCommandKind::GotoLibrary,state,config)}else if state.view==app::View::NowPlaying && matches!(key.code,crossterm::event::KeyCode::Up|crossterm::event::KeyCode::Down|crossterm::event::KeyCode::Home|crossterm::event::KeyCode::End|crossterm::event::KeyCode::PageUp|crossterm::event::KeyCode::PageDown) {queue_key(state,key,config)}else{app::handlers::key_input::handle_key(key,state,config)}
                                    },
                                    Some(Command::PlayerTool{open})=>{similar_window=open; vec![]},
                                    Some(Command::PlayerMode(mode))=>{select_player_mode(state,mode);vec![]},
                                    Some(Command::ExitPlayer)=>{
                                        if state.desktop_player_fullscreen.is_open() {state.desktop_player_fullscreen=app::state::DesktopFullscreenView::Closed;vec![]}
                                        else {state.windowed_presentation.set_workspace(app::windowed_presentation::Workspace::Library);library_reveal_generation=library_reveal_generation.wrapping_add(1);state.desktop_player_visible=false;state.desktop_player_fullscreen=app::state::DesktopFullscreenView::Closed;vec![]}
                                    },
                                    Some(Command::Preference {generation,setting})=>{
                                        if generation!=state.library_generation {continue;}
                                        let mut actions = if matches!(setting, app::state::PresaSetting::Presentation(_)) {
                                            inspection.take(state,std::time::Instant::now(),true).unwrap_or_default()
                                        } else { vec![] };
                                        actions.push(app::action::SettingsAction::ActivatePreference(setting).into());
                                        actions
                                    },
                                    Some(Command::Catalog(_)) => unreachable!("catalog commands are normalized at receipt"),
                                    Some(Command::RememberPalette(key)) => {
                                        if state.palette.history.remember(key) {vec![app::action::SettingsAction::PersistCommandHistory.into()]} else {vec![]}
                                    },
                                    Some(Command::OpenPalette{query,player}) => {
                                        if state.palette.open {surface_epoch=surface_epoch.wrapping_add(1);}
                                        surface_request=surface_request.wrapping_add(1);
                                        {
                                            state.palette.player_context=player;
                                            let mut actions = app::command_palette::open_with_query(state,&query);
                                            if state.station_nav.columns.is_empty() && !state.station_nav.loading {actions.push(app::action::BrowseAction::LoadStations.into());} actions
                                        }
                                    },
                                    Some(Command::ExecutePalette{id,revision,index})=>{
                                        let item={active_surface.as_ref().filter(|model|model.id==id && model.revision==revision && model.palette).and_then(|model|model.rows.get(index)).cloned()};
                                        if let Some(item)=item {
                                            let mut remembered = if let super::surface::Operation::Palette(command) = &item.operation {app::command_palette::remember(command,state)} else {vec![]};
                                            let actions=if let super::surface::Operation::Palette(command @ (PaletteCommandKind::CloseColumn | PaletteCommandKind::GotoQueue | PaletteCommandKind::GotoLibrary)) = item.operation {
                                                state.palette.close();
                                                let _=actor_commands.send(Command::Palette(command));
                                                vec![]
                                            } else {apply_surface_operation(item.operation,state,config)};
                                            remembered.extend(actions); remembered
                                        }else{vec![]}
                                    },
                                    Some(Command::Surface {id,revision,operation}) => {
                                        if let Some((_,title,selected))=sidebar_group.as_mut().filter(|(generation,_,_)|*generation==state.library_generation)
                                            && let Some(model)=super::surface::sidebar_group(state,title,*selected).filter(|model|model.id==id && model.revision==revision) {
                                                let index=match operation {
                                                    super::surface::Operation::Row(index)=>Some(index),
                                                    super::surface::Operation::Key(crossterm::event::KeyCode::Enter|crossterm::event::KeyCode::Right)=>model.rows.get(*selected).and_then(|item|if let super::surface::Operation::Row(index)=item.operation {Some(index)} else {None}),
                                                    super::surface::Operation::Key(crossterm::event::KeyCode::Down)=>{*selected=(*selected+1).min(model.rows.len().saturating_sub(1));None},
                                                    super::surface::Operation::Key(crossterm::event::KeyCode::Up)=>{*selected=selected.saturating_sub(1);None},
                                                    super::surface::Operation::Key(crossterm::event::KeyCode::Esc|crossterm::event::KeyCode::Left)=>{sidebar_group=None;sidebar_cursor=None;None},
                                                    _=>None,
                                                };
                                                if let Some(index)=index.filter(|index|model.rows.iter().any(|row|matches!(row.operation,super::surface::Operation::Row(target) if target==*index))) {let _=actor_commands.send(Command::SidebarOpen{generation:state.library_generation,index});}
                                                continue;
                                            }
                                        if matches!(&operation,super::surface::Operation::Palette(PaletteCommandKind::GotoQueue)) && (active_surface.as_ref().is_some_and(|model|model.id==id && model.revision==revision)) {
                                            state.palette.close();let _=actor_commands.send(Command::ToggleQueue);continue;
                                        }
                                        if super::workspace::project(state).is_some_and(|model|model.id==id && (model.revision==revision || matches!(operation,super::surface::Operation::Key(_)))) {
                                            let actions=apply_surface_operation(operation,state,config);
                                            for action in actions {app::dispatch::dispatch_action(action,state,audio,config,&events).await?;}
                                            continue;
                                        }
                                        if super::radio::visible(state) {
                                            let model=super::surface::radio_surface(state);
                                            if model.id==id && (model.revision==revision || matches!(operation,super::surface::Operation::Key(_))) {
                                                let actions=apply_surface_operation(operation,state,config);
                                                for action in actions {app::dispatch::dispatch_action(action,state,audio,config,&events).await?;}
                                                continue;
                                            }
                                        }
                                        if active_surface.as_ref().is_some_and(|s|s.id==id && (s.revision==revision || matches!(operation,super::surface::Operation::Key(_)))) {
                                            apply_surface_operation(operation,state,config)}else{vec![]}
                                    },
                                    Some(Command::SurfaceEdit {id,field,value}) => {
                                        if super::workspace::project(state).is_some_and(|model|model.id==id) {
                                            for action in super::surface::edit(state,field,value) {app::dispatch::dispatch_action(action,state,audio,config,&events).await?;}
                                            continue;
                                        }
                                        if active_surface.as_ref().is_some_and(|s|s.id==id) {super::surface::edit(state,field,value)}else{vec![]}
                                    },
                                    Some(Command::GuardedActions {generation,target,actions}) => {
                                        if generation==state.library_generation && target.as_ref().is_none_or(|t|super::browser::valid(state,t)) {actions} else {vec![]}
                                    },
                                    Some(Command::JumpLetter {generation,column,identity,letter,second,keyboard}) => {
                                        if presentation.columns.get(column).is_some_and(|c| generation == state.library_generation && c.identity == identity) {
                                            if app::alphabet::jump(state, column, letter, second) {
                                                changes = ProjectionChange::Selection;
                                                navigation_serial += 1;
                                                navigation_origin = super::browser::Origin::AlphabetJump;
                                                if presentation.columns.len() > column + 1 {
                                                    if let Some(nav) = state.browse_nav_mut() { nav.focused_column = column; }
                                                    defer_inspection = keyboard;
                                                    if !keyboard {
                                                        inspection.cancel(state);
                                                        if let Some(row) = state.browse_nav().and_then(|nav| nav.focused()).map(|c| c.selected_index) {
                                                            let actions = select(state,column,row,false);
                                                            for action in actions {app::dispatch::dispatch_action(action,state,audio,config,&events).await?;}
                                                        }
                                                    }
                                                }
                                            }
                                        }
                                        vec![]
                                    },
                                    Some(Command::SaveConnection {owner, draft}) => super::connection::begin(owner, draft, state, &mut connection),
                                    Some(Command::CancelConnection(owner)) => {super::connection::cancel(owner, state, &mut connection); vec![]},
                                    Some(Command::Seek {playback_id,fraction}) => seek_action(state,playback_id,fraction).into_iter().collect(),
                                    Some(Command::FocusDetails {generation,navigation_serial:serial}) => {
                                        if generation==state.library_generation && serial==navigation_serial && super::catalog::preview(state).is_some() {
                                            state.track_pane_focused=true;
                                            state.category_column_focused=false;
                                            state.focus=app::state::Focus::Right;
                                        }
                                        vec![]
                                    },
                                    Some(Command::ClosePreview {generation,navigation_serial: serial}) => {
                                        if generation==state.library_generation && serial==navigation_serial {
                                            inspection.cancel(state);
                                            close_details(state);
                                            desktop_focus=None;
                                        }
                                        vec![]
                                    },
                                    Some(Command::CloseColumn {generation,column,identity}) => {
                                        if close_column(state,&mut inspection,generation,column,&identity) {
                                            desktop_focus=None;
                                            navigation_serial+=1;navigation_origin=super::browser::Origin::Pointer;
                                        }
                                        vec![]
                                    },
                                    Some(Command::FocusColumn {generation,column,identity}) => {
                                        if generation==state.library_generation && super::browser::columns(state).get(column).is_some_and(|c|c.identity==identity) {
                                            app::handlers::key_input::close_browse_column_at(state,column+1);
                                            if let Some(nav)=state.browse_nav_mut() {nav.focused_column=column;}
                                            if let Some(nav)=state.folder_state.as_mut() {nav.focused_column=column;}
                                            desktop_focus=Some((generation,state.browse_category,column));
                                            navigation_serial+=1;navigation_origin=super::browser::Origin::Keyboard;
                                        }
                                        vec![]
                                    },
                                    Some(Command::Palette(command)) => {
                                        if graphical && (sheet_browser || state.desktop_player_visible) && matches!(command,PaletteCommandKind::GotoLibrary) {
                                            sheet_browser=false;
                                            state.desktop_player_fullscreen=app::state::DesktopFullscreenView::Closed;
                                            state.desktop_player_visible=false;
                                            state.windowed_presentation.set_workspace(app::windowed_presentation::Workspace::Library);
                                            library_reveal_generation=library_reveal_generation.wrapping_add(1);
                                            state.palette.close();
                                            continue;
                                        }
                                        if matches!(command,PaletteCommandKind::SetApplicationMode(_)|PaletteCommandKind::CycleApplicationMode)
                                            && let Some(actions)=inspection.take(state,std::time::Instant::now(),true) {
                                                for action in actions {app::dispatch::dispatch_action(action,state,audio,config,&events).await?;}
                                            }
                                        if state.windowed_presentation.active()==Some(app::launch::WindowedMode::Text) {
                                            for action in app::command_palette::run(command,state) {
                                                app::dispatch::dispatch_action(action,state,audio,config,&events).await?;
                                            }
                                            continue;
                                        }
                                        if matches!(command,PaletteCommandKind::OpenAiBrowser) {
                                            let _ = actor_commands.send(Command::SidebarGroup{generation:state.library_generation,title:"AI".into()});
                                            continue;
                                        }
                                        if sheet_browser && matches!(command,PaletteCommandKind::CloseColumn) {
                                            player_reveal_generation = player_reveal_generation.wrapping_add(1);
                                            sheet_root_request = Some(player_reveal_generation);
                                        }
                                        if matches!(command,PaletteCommandKind::CloseColumn) && sidebar_group.is_some() {sidebar_group=None;sidebar_cursor=None;continue;}
                                        if matches!(command,PaletteCommandKind::GotoQueue) {state.palette.close();let _=actor_commands.send(Command::ToggleQueue);continue;}
                                        if matches!(command,PaletteCommandKind::OpenSearch) {
                                            surface_request=surface_request.wrapping_add(1);
                                            if super::workspace::owns(state) {
                                                for action in super::surface::cancel(state,config) {app::dispatch::dispatch_action(action,state,audio,config,&events).await?;}
                                            }
                                        }
                                        if matches!(command,PaletteCommandKind::OpenRadioBrowser|PaletteCommandKind::ConfigureStation(_)|PaletteCommandKind::Downloads(app::downloads::Menu::Open|app::downloads::Menu::Manage)) {
                                            if matches!(command, PaletteCommandKind::ConfigureStation(_)) {
                                                sidebar_group = None;
                                                if sheet_browser || state.desktop_player_visible {
                                                    sheet_browser = true;
                                                    player_reveal_generation = player_reveal_generation.wrapping_add(1);
                                                }
                                            }
                                            library_reveal_generation=library_reveal_generation.wrapping_add(1);
                                        }
                                        if matches!(command,PaletteCommandKind::CloseColumn) && state.track_pane_focused && super::catalog::preview(state).is_some() {
                                            inspection.cancel(state);
                                            close_details(state);
                                            desktop_focus=None;
                                            vec![]
                                        } else if matches!(command,PaletteCommandKind::CloseColumn) && inspection.pending_column().is_some() {
                                            inspection.cancel(state);
                                            navigation_serial+=1;navigation_origin=super::browser::Origin::Keyboard;
                                            vec![]
                                        } else {
                                            if matches!(command,PaletteCommandKind::JumpToArtist(_)|PaletteCommandKind::JumpToAlbum(_)|PaletteCommandKind::GoToRandomAlbum) {inspection.cancel(state);sidebar_cursor=None;desktop_focus=None;}
                                            super::surface::navigate(command, state,config)
                                        }
                                    },
                                    Some(Command::SeekRelative {playback_id,delta_ms}) => if playback_id==state.playback.request_id {vec![crate::app::action::PlaybackAction::SeekRelative(delta_ms).into()]} else {vec![]},
                                    Some(Command::Activate {following}) => {
                                        if super::radio::visible(state) && sidebar_cursor.is_none() && super::surface::project(state).is_none() {
                                            for action in super::radio::key(state,crossterm::event::KeyCode::Enter) {app::dispatch::dispatch_action(action,state,audio,config,&events).await?;}
                                            continue;
                                        }
                                        inspection.cancel(state);

                                        if let Some(index)=sidebar_cursor {let _=actor_commands.send(Command::SidebarOpen{generation:state.library_generation,index});continue;}

                                        navigation_serial+=1;navigation_origin=super::browser::Origin::Keyboard;
                                        if !following {
                                            desktop_focus=None;
                                        }
                                        activate(state, following)
                                    },
                                    Some(Command::Navigate {column_delta, row_delta, grid_columns}) => {
                                        if super::radio::visible(state) && sidebar_cursor.is_none() && super::surface::project(state).is_none() {
                                            use crossterm::event::KeyCode;
                                            let key=if column_delta<0 {KeyCode::Left}else if column_delta>0 {KeyCode::Right}else if row_delta<0 {KeyCode::Up}else{KeyCode::Down};
                                            for action in super::radio::key(state,key) {app::dispatch::dispatch_action(action,state,audio,config,&events).await?;}
                                            continue;
                                        }
                                        if sidebar_cursor.is_none() && !state.track_pane_focused && state.view==app::View::Browse
                                            && let Some(column)=state.browse_nav().map(|nav|nav.focused_column)
                                            && app::view_options::library_grid(state,column) {
                                            if move_album_grid(state,column,column_delta,row_delta,grid_columns) {
                                                if presentation.columns.len() > column + 1 {
                                                    inspection.schedule_album(state,std::time::Instant::now(),presentation.clone());
                                                } else {
                                                    inspection.cancel(state);
                                                }
                                                desktop_focus=Some((state.library_generation,state.browse_category,column));
                                                navigation_serial+=1;
                                                navigation_origin=super::browser::Origin::Keyboard;
                                                changes=ProjectionChange::Selection;
                                                continue;
                                            }
                                            if row_delta!=0 || (column_delta>0 && inspection.pending_column()==Some(column)) {continue;}
                                        }
                                        if column_delta!=0 {inspection.cancel(state);}
                                        if row_delta!=0 && sidebar_cursor.is_none() {defer_inspection=true;changes=ProjectionChange::Selection;}

                                        if sidebar_cursor.is_some() {
                                            if let Some(command)=super::sidebar::navigate(state,&mut sidebar_cursor,column_delta,row_delta) {let _=actor_commands.send(command);}
                                            continue;
                                        }
                                        if state.track_pane_focused && column_delta<0 {
                                            state.track_pane_focused=false;
                                            continue;
                                        }
                                        if state.track_pane_focused && row_delta!=0 {continue;}
                                        let first=super::browser::first_content_column(state);
                                        let focused=state.browse_nav().map(|n|n.focused_column).or_else(||state.folder_state.as_ref().map(|n|n.focused_column)).unwrap_or(first);
                                        if column_delta<0 && state.view==app::View::Browse && focused<=first {
                                            let rows=super::catalog::sidebar(state);
                                            let visible=super::sidebar::visible_rows(&rows,&state.desktop_collapsed_sections,!state.tui_sidebar_visible);
                                            sidebar_cursor=visible.iter().find(|i|rows[**i].active).copied().or_else(||visible.first().copied());
                                            desktop_focus=None;
                                            continue;
                                        }

                                        if column_delta>0 && super::catalog::preview(state).is_some() && (album_info_selected(state) || state.browse_nav().is_some_and(|nav| nav.focused_column+1>=nav.columns.len() || nav.columns.get(nav.focused_column+1).is_some_and(|c|c.details.is_some()))) {
                                            state.track_pane_focused=true;
                                            navigation_serial+=1;navigation_origin=super::browser::Origin::Keyboard;
                                            continue;
                                        }
                                        navigation_serial+=1;navigation_origin=super::browser::Origin::Keyboard;
                                        let position = if matches!(state.view,app::View::Queue|app::View::NowPlaying) {Some((0,state.list_state.queue_index,state.playback_tracks().len(),1))} else if state.browse_category == app::BrowseCategory::Folders {
                                            state.folder_state.as_ref().and_then(|n| n.focused().map(|c| (n.focused_column, c.selected_index, c.items.len(), n.columns.len())))
                                        } else { state.browse_nav().and_then(|n| n.focused().map(|c| (n.focused_column, c.selected_index, c.items.len(), n.columns.len()))) };
                                        if let Some((column, _row, _count, columns)) = position {
                                            let target = column.saturating_add_signed(column_delta as isize).min(columns.saturating_sub(1)).max(super::browser::first_content_column(state).min(columns.saturating_sub(1)));
                                            desktop_focus = Some((state.library_generation, state.browse_category, target));
                                            focus_browse_column(state,target);
                                            if let Some(nav) = state.folder_state.as_mut() { nav.focused_column = target; }
                                            if row_delta != 0 {
                                                state.focus=app::state::Focus::Right;state.category_column_focused=false;
                                                let key=if row_delta>0 {crossterm::event::KeyCode::Down}else{crossterm::event::KeyCode::Up};
                                                let key=crossterm::event::KeyEvent::new(key,crossterm::event::KeyModifiers::NONE);
                                                if state.view==app::View::NowPlaying {queue_key(state,key,config)}else if state.view==app::View::Browse && (state.browse_category==app::BrowseCategory::Playlists || state.list_filter.active) {navigate_browser_rows(state,row_delta)}else{
                                                    let mut actions=vec![];
                                                    for _ in 0..row_delta.unsigned_abs() {actions=app::handlers::key_input::handle_column_navigation(key,state);}
                                                    actions
                                                }
                                            }
                                            else { vec![] }
                                        } else {vec![]}
                                    },
                                    Some(Command::Select {target, mode, origin, intent}) => {
                                        sidebar_cursor=None;
                                        if !super::browser::valid(state,&target) {vec![]}
                                        else {
                                            inspection.cancel(state);
                                            navigation_serial+=1;navigation_origin=origin;
                                            if target.column != super::browser::PLAYER_QUEUE {
                                                let enter_child = sheet_browser && mode == super::browser::Selection::Single && intent == super::browser::Intent::Inspect;
                                                desktop_focus = Some((target.generation, state.browse_category, target.column + usize::from(enter_child)));
                                            }
                                            let actions = select_target(state,&target,mode,intent);
                                            if !sheet_browser && mode == super::browser::Selection::Single && intent == super::browser::Intent::Inspect {
                                                show_requested_album(state, &actions);
                                            }
                                            actions
                                        }
                                    },
                                    None => vec![SystemAction::Quit.into()],
                                }},
                                Some(event) = completions.recv() => app::runtime::reduce(event, state, config, &events),
                                _ = text_timer.tick(), if state.windowed_presentation.active()==Some(app::launch::WindowedMode::Text) && text_continuous => {
                                    changes=ProjectionChange::Playback;vec![]
                                },
                                _ = timer.tick() => {
                                    let polled=clock.poll(state,audio);
                                    let passive=polled.iter().all(|event| matches!(event,app::Event::Tick));
                                    let mut actions:Vec<_>=polled.into_iter().flat_map(|event|app::runtime::reduce(event,state,config,&events)).collect();
                                    if let Some(ready)=inspection.take(state,std::time::Instant::now(),false){actions.extend(ready);changes=ProjectionChange::Content;}else{changes=if !passive || !actions.is_empty() {ProjectionChange::Content} else {ProjectionChange::Playback};}
                                    actions
                                },
                            };
                            if defer_inspection {
                                let focused=state.browse_nav().map(|nav|nav.focused_column).or_else(||state.folder_state.as_ref().map(|nav|nav.focused_column));
                                if let Some(column) = focused
                                    && presentation.shows_album_after(column)
                                    && state.browse_nav().and_then(|nav| nav.focused()?.selected_item()).is_some_and(|item| matches!(item, app::state::BrowseItem::Album { .. }))
                                {
                                    inspection.schedule_album(state,std::time::Instant::now(),presentation.clone());
                                    continue;
                                }
                                if actions.is_empty()
                                    && let Some(column)=focused.filter(|column| presentation.columns.len()>column+1) {
                                        let row=state.browse_nav().and_then(|nav|nav.columns.get(column).map(|c|c.selected_index)).or_else(||state.folder_state.as_ref().and_then(|nav|nav.columns.get(column).map(|c|c.selected_index)));
                                        if let Some(row)=row {actions=select(state,column,row,false);}
                                    }
                                inspection.schedule(state,std::mem::take(&mut actions),std::time::Instant::now(),presentation.clone());
                            }
                            for action in actions {
                                if state.windowed_presentation.active()!=Some(app::launch::WindowedMode::Text) {
                                match &action {
                                    Action::Search(app::action::SearchAction::OpenArtistRadioPicker) => {state.desktop_library_root=app::state::LibraryRoot::Radio;state.view=app::View::Browse;state.browse_category=app::BrowseCategory::Library;state.sources.nav_collection=None;state.desktop_player_visible=false;library_reveal_generation=library_reveal_generation.wrapping_add(1);},
                                    Action::Search(app::action::SearchAction::OpenAdventureLauncher|app::action::SearchAction::OpenAdventureLauncherWithStart{..}) => {state.desktop_library_root=app::state::LibraryRoot::Journey;state.view=app::View::Browse;state.browse_category=app::BrowseCategory::Library;state.sources.nav_collection=None;state.desktop_player_visible=false;library_reveal_generation=library_reveal_generation.wrapping_add(1);},
                                    Action::Navigation(app::action::NavigationAction::ToggleSidebar)
                                        if (sheet_browser || state.desktop_player_visible) => {
                                        sheet_browser = !sheet_browser;
                                        state.desktop_player_visible = !sheet_browser;
                                        let workspace = if sheet_browser {
                                            library_reveal_generation=library_reveal_generation.wrapping_add(1);
                                            app::windowed_presentation::Workspace::Library
                                        } else {
                                            player_reveal_generation=player_reveal_generation.wrapping_add(1);
                                            app::windowed_presentation::Workspace::NowPlaying
                                        };
                                        state.windowed_presentation.set_workspace(workspace);
                                        continue;
                                    }
                                    Action::Navigation(app::action::NavigationAction::SetView(app::View::NowPlaying))
                                        => {
                                        let opening = !state.desktop_player_visible && !sheet_browser;
                                        let previous = updates.borrow();
                                        let focused_content = previous.sheet_shows_inspector() || (previous.sidebar_cursor.is_none()
                                            && previous.columns.get(previous.focused_column).is_some_and(|column| !column.hidden)
                                            && (desktop_focus.is_some() || previous.focused_column > 0 || (!state.category_column_focused && state.focus == app::state::Focus::Right)));
                                        sheet_browser = opening && state.tui_sidebar_visible;
                                        state.desktop_player_visible=!sheet_browser;
                                        state.windowed_presentation.set_workspace(app::windowed_presentation::Workspace::NowPlaying);
                                        player_reveal_generation=player_reveal_generation.wrapping_add(1);
                                        sheet_root_request = (sheet_browser && !focused_content).then_some(player_reveal_generation);
                                        state.palette.close();
                                        continue;
                                    },
                                    Action::Navigation(app::action::NavigationAction::SetView(app::View::Queue)) => {
                                        queue_open = true;
                                        state.docked_queue.set_visible(true);
                                        state.palette.close();
                                        continue;
                                    },
                                    Action::Navigation(app::action::NavigationAction::ToggleFullscreen)=>{
                                        state.desktop_player_fullscreen=match state.desktop_player_fullscreen {app::state::DesktopFullscreenView::Closed=>app::state::DesktopFullscreenView::Visualizer,_=>app::state::DesktopFullscreenView::Closed};
                                        if state.desktop_player_fullscreen.is_open(){player_reveal_generation=player_reveal_generation.wrapping_add(1);state.desktop_player_visible=true;}state.palette.close();continue;
                                    },
                                    Action::Navigation(app::action::NavigationAction::DesktopFullscreen(mode))=>{state.desktop_player_fullscreen = *mode;player_reveal_generation=player_reveal_generation.wrapping_add(1);state.desktop_player_visible=true;state.palette.close();continue;},
                                    Action::Navigation(app::action::NavigationAction::FullscreenArtwork)=>{state.desktop_player_fullscreen=app::state::DesktopFullscreenView::Artwork;player_reveal_generation=player_reveal_generation.wrapping_add(1);state.desktop_player_visible=true;state.palette.close();continue;},
                                    Action::Navigation(app::action::NavigationAction::SetView(app::View::Browse)) | Action::Navigation(app::action::NavigationAction::SetCategory{..})=>{state.windowed_presentation.set_workspace(app::windowed_presentation::Workspace::Library);library_reveal_generation=library_reveal_generation.wrapping_add(1);state.desktop_player_visible=false;state.desktop_player_fullscreen=app::state::DesktopFullscreenView::Closed;},
                                    _=>{},
                                }
                                }
                                let jump = matches!(&action,Action::Browse(app::action::BrowseAction::OpenInLibrary{..}));
                                if jump {state.windowed_presentation.set_workspace(app::windowed_presentation::Workspace::Library);sidebar_cursor=None;desktop_focus=None;inspection.cancel(state);navigation_serial+=1;navigation_origin=super::browser::Origin::LibraryJump;}

                                let undo = matches!(&action,Action::Navigation(app::action::NavigationAction::Undo|app::action::NavigationAction::Back));
                                if matches!(action, Action::Navigation(app::action::NavigationAction::ToggleSidebar))
                                    && state.tui_sidebar_visible
                                    && let Some(group) = sidebar_cursor.and_then(|index| updates.borrow().sidebar.get(index).and_then(|row| row.parent))
                                {
                                    sidebar_cursor = updates.borrow().sidebar.iter().position(|row| row.header && row.label == group.label());
                                }
                                let previous_restore = state.jump_history.restored;
                                let previous_jump = state.jump_history.head();
                                let playlist_revision = state.playlist_revision;
                                let cursor_playlist = sidebar_cursor.and_then(|index| updates.borrow().sidebar.get(index).and_then(|row| row.playlist_key.clone()));
                                let dispatched=app::dispatch::dispatch_action(action,state,audio,config,&events).await;
                                if let Err(error)=dispatched {state.set_status(error.to_string());}
                                if state.playlist_revision != playlist_revision
                                    && let Some(key) = cursor_playlist { sidebar_cursor = super::catalog::sidebar(state).iter().position(|row| row.playlist_key.as_ref() == Some(&key)); }
                                let nested_jump = !jump && state.jump_history.head()!=previous_jump && state.jump_history.restored==previous_restore;
                                if nested_jump {sidebar_cursor=None;desktop_focus=None;inspection=Default::default();navigation_serial+=1;navigation_origin=super::browser::Origin::LibraryJump;}
                                if jump || nested_jump {sidebar_group=None;library_reveal_generation=library_reveal_generation.wrapping_add(1);state.desktop_player_visible=false;state.desktop_player_fullscreen=app::state::DesktopFullscreenView::Closed;}
                                if undo && previous_restore!=state.jump_history.restored {navigation_serial+=1;navigation_origin=super::browser::Origin::LibraryJump;if state.desktop_player_visible {player_reveal_generation=player_reveal_generation.wrapping_add(1);}else {library_reveal_generation=library_reveal_generation.wrapping_add(1);}}
                            }
                            if state.should_quit { break; }
                        }
                        Ok::<_, anyhow::Error>(())
                    }).await;
                    drop(tasks);
                    if !live.shutdown().await { anyhow::bail!("Background work timed out at shutdown"); }
                    result
                });
                runtime.shutdown_timeout(std::time::Duration::from_secs(3));
                result
            })();
            if let Err(error) = result {
                let message = error.to_string();
                let _ = ready.send(Err(message.clone()));
                let previous = updates.borrow().clone();
                updates.send_replace(Snapshot { status: message.clone(), error: Some(message), retry_library: false, loading: None, ..previous });
            }
        })?;
        initialized.recv()?.map_err(anyhow::Error::msg)?;
        Ok(Self {
            commands: CommandPort::new(commands, 1),
            snapshot,
            worker: Some(worker),
        })
    }
}
impl Drop for Engine {
    fn drop(&mut self) {
        let _ = self
            .commands
            .sender
            .send(Command::Action(SystemAction::Quit.into()));
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn select_player_mode(state: &mut AppState, mode: usize) {
    use app::state::DesktopFullscreenView as FullscreenView;
    if mode == 0 {
        state.desktop_player_fullscreen = if state.desktop_player_fullscreen.has_transport() {
            FullscreenView::ArtworkTransport
        } else {
            FullscreenView::Artwork
        };
    } else {
        state.visualizer_tab = app::state::VisualizerTab::ALL
            [(mode - 1).min(app::state::VisualizerTab::ALL.len() - 1)];
        if state.desktop_player_fullscreen.is_open() {
            state.desktop_player_fullscreen = if state.desktop_player_fullscreen.has_transport() {
                FullscreenView::VisualizerTransport
            } else {
                FullscreenView::Visualizer
            };
        }
    }
}

fn queue_key(
    state: &mut AppState,
    key: crossterm::event::KeyEvent,
    config: &crate::config::Config,
) -> Vec<Action> {
    if !state.docked_queue.history() && key.code == crossterm::event::KeyCode::Enter {
        return super::queue::play_at(state, state.list_state.queue_index);
    }
    let view = state.view;
    let focus = state.focus;
    let category_focus = state.category_column_focused;
    state.view = app::View::Queue;
    state.now_playing_focus = app::state::NowPlayingFocus::Tracks;
    let actions = app::handlers::key_input::handle_key(key, state, config);
    state.view = view;
    if view == app::View::Browse {
        state.focus = focus;
        state.category_column_focused = category_focus;
    }
    actions
}

fn focus_browse_column(state: &mut AppState, target: usize) {
    if let Some(nav) = state.browse_nav_mut() {
        let entering = nav.focused_column != target;
        if let Some(column) = nav.columns.get_mut(target) {
            if column.has_album_details() {
                if entering {
                    column.header_selection = app::state::ColumnHeaderSelection::AlbumDetails;
                }
            } else {
                column.header_selection = app::state::ColumnHeaderSelection::Items;
            }
            nav.focused_column = target;
        }
    }
}

fn album_info_selected(state: &AppState) -> bool {
    state
        .browse_nav()
        .and_then(|n| n.focused())
        .is_some_and(|c| {
            c.has_album_details()
                && c.header_selection == app::state::ColumnHeaderSelection::AlbumDetails
        })
}
fn select_album_info(state: &mut AppState, column: usize) {
    if let Some(nav) = state.browse_nav_mut()
        && nav
            .columns
            .get(column)
            .is_some_and(|c| c.has_album_details())
    {
        nav.focused_column = column;
        nav.columns.truncate(column + 1);
        nav.columns[column].header_selection = app::state::ColumnHeaderSelection::AlbumDetails;
        state.category_column_focused = false;
        state.focus = app::state::Focus::Right;
    }
}

// Resolve keyboard activation in the actor, after earlier pointer/navigation commands.
// A UI snapshot can still contain the previous selection during a rapid click + Enter.
fn activate(state: &mut AppState, following: bool) -> Vec<Action> {
    if album_info_selected(state) {
        if let Some(index) = state.browse_nav().map(|nav| nav.focused_column) {
            app::details::open_album_notes(state, index);
        }
        return vec![];
    }
    let column = if matches!(state.view, app::View::Queue | app::View::NowPlaying) {
        0
    } else if state.browse_category == app::BrowseCategory::Folders {
        state
            .folder_state
            .as_ref()
            .map_or(0, |nav| nav.focused_column)
    } else {
        state.browse_nav().map_or(0, |nav| nav.focused_column)
    };
    let Some(projected) = super::browser::columns(state).get(column).cloned() else {
        return vec![];
    };
    let Some(target) = projected.target(state.library_generation, column, projected.selected)
    else {
        return vec![];
    };
    if !following && state.view == app::View::Browse && projected.album_grid {
        return select(state, column, target.row, false);
    }
    select_target(
        state,
        &target,
        super::browser::Selection::Single,
        if following {
            super::browser::Intent::PlayFollowing
        } else {
            super::browser::Intent::Play
        },
    )
}

fn select(state: &mut AppState, column: usize, row: usize, play: bool) -> Vec<Action> {
    use app::action::{FolderAction, QueueAction};
    if column == super::browser::PLAYER_QUEUE
        || matches!(state.view, app::View::Queue | app::View::NowPlaying)
    {
        return if play && row < state.playback_tracks().len() {
            if state.playback_mode == app::state::PlaybackMode::Radio {
                vec![app::action::RadioAction::JumpToRadioTrack(row).into()]
            } else {
                vec![QueueAction::JumpToQueueIndex(row).into()]
            }
        } else {
            vec![]
        };
    }
    if state.browse_category == app::BrowseCategory::Folders {
        let Some(nav) = state.folder_state.as_mut() else {
            return vec![];
        };
        let Some(item) = nav
            .columns
            .get(column)
            .and_then(|c| c.items.get(row))
            .cloned()
        else {
            return vec![];
        };
        nav.focused_column = column;
        nav.columns[column].selected_index = row;
        nav.columns.truncate(column + 1);
        return if item.item_type == crate::library::models::FolderItemType::Folder {
            vec![
                FolderAction::NavigateIntoFolder {
                    folder_key: item.key,
                    replace_child: true,
                }
                .into(),
            ]
        } else if play {
            vec![FolderAction::PlayFolderTrack { track_index: row }.into()]
        } else {
            vec![]
        };
    }
    let Some(nav) = state.browse_nav_mut() else {
        return vec![];
    };
    if nav
        .columns
        .get(column)
        .and_then(|c| c.items.get(row))
        .is_none()
    {
        return vec![];
    }
    nav.focused_column = column;
    nav.columns[column].selected_index = row;
    nav.columns.truncate(column + 1);
    if play {
        match nav.columns[column].items[row].clone() {
            app::state::BrowseItem::Album { key, title, .. } => {
                return vec![
                    QueueAction::PlayAlbumNow {
                        rating_key: key,
                        title,
                    }
                    .into(),
                ];
            }
            app::state::BrowseItem::Playlist { key, title, .. } => {
                return vec![
                    QueueAction::PlayPlaylistNow {
                        playlist_key: key,
                        title,
                    }
                    .into(),
                ];
            }
            app::state::BrowseItem::ArtistInfo {
                artist_key,
                artist_name,
                ..
            } => {
                return vec![
                    app::action::SearchAction::ShowArtistInfo {
                        artist_key,
                        artist_name,
                    }
                    .into(),
                ];
            }
            _ => {}
        }
        if let Some(track) = nav.columns[column].tracks.get(row).cloned() {
            return vec![QueueAction::PlayTrack(Box::new(track)).into()];
        }
    }
    app::browse_drill::drill_selection(
        state,
        state.browse_category,
        app::browse_drill::Drill::Enter,
    )
}

fn move_album_grid(
    state: &mut AppState,
    column: usize,
    horizontal: i8,
    vertical: i8,
    columns: usize,
) -> bool {
    let Some(data) = state.browse_nav().and_then(|nav| nav.columns.get(column)) else {
        return false;
    };
    let filtered = state.list_filter.results.as_ref().filter(|_| {
        state.list_filter.active
            && state.list_filter.column == column
            && state.list_filter.category == state.browse_category
    });
    let raw = |pos: usize| filtered.map_or(Some(pos), |r| r.matched_indices.get(pos).copied());
    let count = filtered.map_or(data.items.len(), |r| r.matched_indices.len());
    if count == 0 {
        return false;
    }
    let current = filtered
        .map_or(data.selected_index, |r| {
            r.matched_indices
                .iter()
                .position(|&i| i == data.selected_index)
                .unwrap_or(0)
        })
        .min(count - 1);
    let first = (0..count)
        .take_while(|&p| {
            !matches!(
                raw(p).and_then(|i| data.items.get(i)),
                Some(app::state::BrowseItem::Album { .. } | app::state::BrowseItem::Artist { .. })
            )
        })
        .count();
    let grid = app::view_options::AlbumGrid { first, columns };
    let Some(position) = grid.neighbor(current, count, horizontal, vertical) else {
        return false;
    };
    let Some(index) = raw(position).filter(|&i| i < data.items.len()) else {
        return false;
    };
    if filtered.is_some() {
        state.list_filter.selected = position;
    }
    let Some(nav) = state.browse_nav_mut() else {
        return false;
    };
    let changed = nav.columns[column].selected_index != index;
    if changed {
        nav.columns.truncate(column + 1);
    }
    let data = &mut nav.columns[column];
    if data.playlist_editing && data.grouped_by_album() {
        data.selected_index = index;
    } else {
        super::browser::selection(
            &mut data.selected_index,
            &mut data.selected_set,
            &mut data.selection_anchor,
            index,
            super::browser::Selection::Single,
            true,
        );
    }
    data.header_selection = app::state::ColumnHeaderSelection::Items;
    state.focus = app::state::Focus::Right;
    state.category_column_focused = false;
    true
}

fn show_requested_album(state: &mut AppState, actions: &[Action]) {
    use app::action::MillerAction;
    if !actions.iter().any(|action| {
        matches!(
            action,
            Action::Miller(
                MillerAction::LoadAlbumTracksForMiller { .. }
                    | MillerAction::LoadGenreTracksForMiller { .. }
            )
        )
    }) {
        return;
    }
    let Some(app::state::BrowseItem::Album { key, title, .. }) =
        state.browse_nav().and_then(|nav| nav.selected_item())
    else {
        return;
    };
    let tracks = app::sources::navidrome::effects::cached_album_tracks(state, key);
    let mut child = app::state::BrowseColumn::new_with_tracks(
        format!("tracks — {title}"),
        state.track_items(&tracks),
        tracks,
    );
    child.play_all_row = Some(app::state::PlayAllRow::Album {
        rating_key: key.clone(),
        title: title.clone(),
    });
    state.initialize_column_artwork(&mut child);
    if let Some(nav) = state.browse_nav_mut() {
        nav.replace_child_column(child);
    }
}

fn navigate_browser_rows(state: &mut AppState, delta: i8) -> Vec<Action> {
    let column = state
        .browse_nav()
        .map(|nav| nav.focused_column)
        .or_else(|| state.folder_state.as_ref().map(|nav| nav.focused_column))
        .unwrap_or(0);
    let Some(data) = super::browser::columns(state).get(column).cloned() else {
        return vec![];
    };
    let filtered = (state.list_filter.active
        && state.list_filter.column == column
        && !state.list_filter.query.trim().is_empty())
    .then_some(state.list_filter.results.as_ref())
    .flatten();
    let row = if let Some(filtered) = filtered {
        let position = filtered
            .matched_indices
            .iter()
            .position(|row| *row == data.selected)
            .unwrap_or(0);
        filtered
            .matched_indices
            .get(
                position
                    .saturating_add_signed(delta as isize)
                    .min(filtered.matched_indices.len().saturating_sub(1)),
            )
            .copied()
    } else {
        (!data.rows.is_empty()).then(|| {
            data.selected
                .saturating_add_signed(delta as isize)
                .min(data.rows.len() - 1)
        })
    };
    let Some(target) = row.and_then(|row| data.target(state.library_generation, column, row))
    else {
        return vec![];
    };
    let inspect = data.rows[target.row].kind != super::browser::Kind::Track;
    select_target(
        state,
        &target,
        super::browser::Selection::Single,
        if inspect {
            super::browser::Intent::Inspect
        } else {
            super::browser::Intent::Focus
        },
    )
}

fn seek_action(state: &AppState, playback_id: u64, fraction: f32) -> Option<Action> {
    (playback_id == state.playback.request_id
        && fraction.is_finite()
        && state.playback.duration_ms > 0)
        .then(|| {
            crate::app::action::PlaybackAction::Seek(
                (fraction.clamp(0., 1.) as f64 * state.playback.duration_ms as f64).round() as u64,
            )
            .into()
        })
}
fn select_target(
    state: &mut AppState,
    target: &super::browser::Target,
    mode: super::browser::Selection,
    intent: super::browser::Intent,
) -> Vec<Action> {
    use super::browser::selection;
    if !super::browser::valid(state, target) {
        return vec![];
    }
    use app::sources::navidrome::{NavAction, commands::Command as Server, playlist_edit};
    if let super::browser::Intent::EditPlaylist(edit) = intent {
        return state
            .browse_nav()
            .and_then(|n| n.columns.get(target.column))
            .and_then(|c| playlist_edit::row_command(state, c, target.row, edit))
            .map(|c| vec![NavAction::Command(c).into()])
            .unwrap_or_default();
    }
    if intent == super::browser::Intent::AddTracksToPlaylist {
        return super::browser::target_column(state, target.column)
            .and_then(|c| playlist_edit::addition(&c.tracks, &c.selected_set, target.row))
            .map(|a| vec![NavAction::Command(Server::ChoosePlaylist(a)).into()])
            .unwrap_or_default();
    }
    if intent == super::browser::Intent::OpenAlbumDetails {
        return state
            .browse_nav()
            .and_then(|nav| nav.columns.get(target.column))
            .and_then(|column| column.items.get(target.row))
            .and_then(app::library_details::browse_destination)
            .map(|(track, destination)| {
                vec![
                    app::action::BrowseAction::OpenDetailsInLibrary {
                        track: Box::new(track),
                        destination,
                    }
                    .into(),
                ]
            })
            .unwrap_or_default();
    }
    if intent == super::browser::Intent::AddAlbumToPlaylist {
        return vec![
            NavAction::Command(Server::ChoosePlaylist(playlist_edit::Addition::Album(
                target.key.clone(),
            )))
            .into(),
        ];
    }
    if intent == super::browser::Intent::ManageDownload {
        return state
            .browse_nav()
            .and_then(|nav| nav.columns.get(target.column))
            .and_then(|column| app::downloads::item_command(state, column, target.row))
            .map(|(_, command)| vec![command.into()])
            .unwrap_or_default();
    }
    let projected = super::browser::target_column(state, target.column).expect("validated target");
    if projected.rows[target.row].download_id.is_some() {
        return vec![];
    }
    if intent == super::browser::Intent::Download {
        let Some(column) = state
            .browse_nav()
            .and_then(|nav| nav.columns.get(target.column))
        else {
            return vec![];
        };
        return match column.items.get(target.row) {
            Some(app::state::BrowseItem::Album { key, .. }) => {
                vec![app::downloads::Command::Album(key.clone()).into()]
            }
            Some(app::state::BrowseItem::Playlist { key, .. }) => {
                vec![app::downloads::Command::Playlist(key.clone()).into()]
            }
            _ => vec![],
        };
    }
    if target.column != super::browser::PLAYER_QUEUE {
        state.track_pane_focused = false;
        state.focus = app::state::Focus::Right;
        state.category_column_focused = false;
    }
    let multi = !matches!(
        projected.rows[target.row].kind,
        super::browser::Kind::Info | super::browser::Kind::Description
    );
    if target.column == super::browser::PLAYER_QUEUE
        || matches!(state.view, app::View::Queue | app::View::NowPlaying)
    {
        let mut selected = state.list_state.queue_index;
        selection(
            &mut selected,
            &mut state.queue.selected,
            &mut state.queue.selection_anchor,
            target.row,
            mode,
            multi,
        );
        state.list_state.queue_index = selected;
    } else if state.browse_category == app::BrowseCategory::Folders {
        if let Some(nav) = state.folder_state.as_mut() {
            nav.focused_column = target.column;
            let c = &mut nav.columns[target.column];
            selection(
                &mut c.selected_index,
                &mut c.selected_set,
                &mut c.selection_anchor,
                target.row,
                mode,
                multi,
            );
        }
    } else if let Some(nav) = state.browse_nav_mut() {
        nav.focused_column = target.column;
        if projected.playlist_editing
            && mode == super::browser::Selection::Extend
            && (nav.columns[target.column].grouped_by_album()
                || !nav.columns[target.column].playlist_positions.is_empty())
        {
            let col = &nav.columns[target.column];
            let start = col.selection_anchor.unwrap_or(col.selected_index);
            playlist_edit::mark_group_rows(
                &mut nav.columns,
                target.column,
                (start.min(target.row)..=start.max(target.row)).map(|row| (row, Some(true))),
            );
            nav.columns[target.column].selected_index = target.row;
            return vec![];
        }
        if projected.playlist_editing
            && matches!(
                mode,
                super::browser::Selection::Check | super::browser::Selection::Toggle
            )
            && playlist_edit::mark_group_row(&mut nav.columns, target.column, target.row, None)
        {
            nav.columns[target.column].selection_anchor = Some(target.row);
            return vec![];
        }
        let c = &mut nav.columns[target.column];
        c.header_selection = app::state::ColumnHeaderSelection::Items;
        if projected.playlist_editing && (c.grouped_by_album() || !c.playlist_positions.is_empty())
        {
            c.selected_index = target.row;
        } else {
            selection(
                &mut c.selected_index,
                &mut c.selected_set,
                &mut c.selection_anchor,
                target.row,
                mode,
                multi,
            );
        }
    }
    if state.list_filter.active
        && state.list_filter.column == target.column
        && let Some(position) = state.list_filter.results.as_ref().and_then(|results| {
            results
                .matched_indices
                .iter()
                .position(|row| *row == target.row)
        })
    {
        state.list_filter.selected = position;
    }
    if intent == super::browser::Intent::Focus {
        return vec![];
    }
    if intent == super::browser::Intent::PlayFollowing {
        if state.browse_category == app::BrowseCategory::Folders {
            return vec![app::action::FolderAction::PlayFolderTracks.into()];
        }
        if !matches!(state.view, app::View::Queue | app::View::NowPlaying)
            && let Some(column) = state
                .browse_nav()
                .and_then(|nav| nav.columns.get(target.column))
        {
            let tracks = column.ready_tracks_from(target.row);
            if !tracks.is_empty() {
                return vec![app::action::QueueAction::PlayTracksNow(tracks).into()];
            }
        }
    }
    if intent == super::browser::Intent::Inspect
        && projected.rows[target.row].kind == super::browser::Kind::Album
        && state.view == app::View::Browse
        && state.browse_category != app::BrowseCategory::Folders
    {
        return app::browse_drill::drill_selection(
            state,
            state.browse_category,
            app::browse_drill::Drill::Click,
        );
    }
    let mut actions = select(
        state,
        target.column,
        target.row,
        matches!(
            intent,
            super::browser::Intent::Play | super::browser::Intent::PlayFollowing
        ),
    );
    if projected.rows[target.row].kind == super::browser::Kind::Track
        && intent == super::browser::Intent::Inspect
        && target.column != super::browser::PLAYER_QUEUE
        && actions.is_empty()
    {
        actions.push(app::action::BrowseAction::OpenTrackDetails.into());
    }
    actions
}

fn apply_surface_operation(
    operation: super::surface::Operation,
    state: &mut AppState,
    config: &mut crate::config::Config,
) -> Vec<Action> {
    let previous = state.view;
    let queue_context = state.palette.open && state.palette.player_context;
    if queue_context {
        state.view = app::View::Queue;
    }
    let actions = super::surface::apply(operation, state, config);
    if queue_context && state.view == app::View::Queue {
        state.view = previous;
    }
    actions
}

fn close_details(state: &mut AppState) {
    if let Some(nav) = state.browse_nav_mut()
        && let Some(index) = nav
            .columns
            .iter()
            .position(|column| column.details.is_some())
    {
        nav.columns.truncate(index);
        nav.focused_column = nav.focused_column.min(index.saturating_sub(1));
    }
    if let Some(column) = state
        .browse_nav_mut()
        .and_then(|nav| nav.columns.get_mut(nav.focused_column))
    {
        column.header_selection = app::state::ColumnHeaderSelection::Items;
    }
    state.track_pane_open = false;
    state.track_pane_focused = false;
    state.track_pane_index = 0;
    state.sonic_details = None;
}

fn close_column(
    state: &mut AppState,
    inspection: &mut super::navigation::Inspection,
    generation: u64,
    column: usize,
    identity: &str,
) -> bool {
    if generation != state.library_generation {
        return false;
    }
    let visible = inspection.project(super::navigation::Presentation {
        columns: super::browser::columns(state),
        ..Default::default()
    });
    if !visible
        .columns
        .get(column)
        .is_some_and(|current| !current.hidden && current.identity == identity)
    {
        return false;
    }
    inspection.cancel(state);
    app::handlers::key_input::close_browse_column_at(state, column);
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn scrolling_keeps_discrete_commands_in_order() {
        let (tx, mut inbox) = channel::unbounded_channel();
        let port = CommandPort::new(tx, 0);
        let viewport = |offset| Command::Viewport {
            generation: 1,
            column: 0,
            identity: "albums".into(),
            rows: vec![(offset, String::new())],
        };
        for offset in 0..512 {
            assert!(port.try_send(viewport(offset)).is_ok());
        }
        use app::sources::navidrome::{NavAction, commands, playlist_edit::Addition};
        let drop_album = super::super::PlaylistDrag {
            generation: 1,
            label: "Album".into(),
            addition: Addition::Album("first-library-album".into()),
        }
        .add_to("first-library-playlist".into());
        port.try_send(drop_album).unwrap();
        port.try_send(Command::Palette(PaletteCommandKind::SwitchLibrary))
            .unwrap();
        port.try_send(viewport(520)).unwrap();
        drop(port);
        let mut pending = None;
        assert!(
            matches!(next_input(&mut inbox,&mut pending).await, Some(Command::Viewport { rows,.. }) if rows[0].0==511)
        );
        assert!(matches!(
            next_input(&mut inbox, &mut pending).await,
            Some(Command::GuardedActions { generation: 1, actions, .. })
                if matches!(actions.as_slice(), [Action::Source(app::sources::SourceAction::Navidrome(nav))]
                if matches!(nav.as_ref(), NavAction::Command(commands::Command::Append {
                    playlist, addition: Addition::Album(key)
                }) if playlist == "first-library-playlist" && key == "first-library-album"))
        ));
        assert!(matches!(
            next_input(&mut inbox, &mut pending).await,
            Some(Command::Palette(PaletteCommandKind::SwitchLibrary))
        ));
        assert!(
            matches!(next_input(&mut inbox,&mut pending).await, Some(Command::Viewport { rows,.. }) if rows[0].0==520)
        );
        assert!(next_input(&mut inbox, &mut pending).await.is_none());
    }

    use crate::library::models::{FolderColumn, FolderItem, FolderNavigationState};

    #[cfg(target_os = "macos")]
    #[test]
    #[ignore = "requires a muted loopback catalog profile and explicit native audio opt-in"]
    fn live_windowed_switch_preserves_columns_and_accepts_text_navigation() {
        let config = crate::config::load_config().unwrap();
        assert!(
            config.navidrome_sources[0]
                .url
                .starts_with("http://127.0.0.1:")
        );
        assert_eq!(config.playback.default_volume, 0.0);
        assert_eq!(std::env::var("PRESA_TEST_NATIVE_AUDIO").as_deref(), Ok("1"));
        let engine = Engine::start_mode(
            false,
            app::launch::Mode::Windowed(app::launch::WindowedMode::Gui),
        )
        .unwrap();
        let runtime = tokio::runtime::Runtime::new().unwrap();
        runtime.block_on(async {
            async fn wait(
                stage: &str,
                updates: &mut watch::Receiver<Snapshot>,
                predicate: impl Fn(&Snapshot) -> bool,
            ) -> Snapshot {
                tokio::time::timeout(std::time::Duration::from_secs(12), async {
                    loop {
                        let snapshot = updates.borrow().clone();
                        if predicate(&snapshot) {
                            return snapshot;
                        }
                        updates.changed().await.unwrap();
                    }
                })
                .await
                .unwrap_or_else(|_| {
                    let snapshot = updates.borrow();
                    let headings: Vec<_> = snapshot.columns.iter().map(|c| (&c.title,c.rows.len())).collect();
                    let frame = snapshot.text_frame.as_ref().map(|frame| frame.frame.cells.iter().map(|row| row.iter().map(|cell| cell.text.as_str()).collect::<String>()).collect::<Vec<_>>().join("\n"));
                    panic!("Timed out waiting for {stage}: {:?}, columns {headings:?}, frame {frame:?}", snapshot.presentation);
                })
            }
            let mut updates = engine.snapshot.clone();
            let initial = wait("catalog", &mut updates, |snapshot| {
                !snapshot.columns.is_empty() && snapshot.columns[0].rows.len() > 5
            })
            .await;
            let artist = initial.columns[0].rows.iter().position(|row| row.title == "A Artist").unwrap();
            let target = initial.columns[0].target(initial.generation, 0, artist).unwrap();
            let album = target.key.strip_suffix("artist-0").unwrap().to_owned() + "album-0-0";
            engine.commands.try_send(Command::Action(app::action::QueueAction::PlayAlbumNow {
                rating_key: album,
                title: "A Album 1".into(),
            }.into())).unwrap();
            let playback = wait("fixture playback", &mut updates, |s| s.playing && s.playback_id != initial.playback_id).await;
            engine.commands.try_send(Command::Select {
                target,
                mode: super::super::browser::Selection::Single,
                origin: super::super::browser::Origin::Pointer,
                intent: super::super::browser::Intent::Focus,
            }).unwrap();
            wait("artist focus", &mut updates, |s| s.columns[0].selected == artist).await;
            engine
                .commands
                .try_send(Command::Palette(PaletteCommandKind::SetApplicationMode(
                    app::launch::ApplicationMode::Text,
                )))
                .unwrap();
            let preparing = wait("text transition", &mut updates, |snapshot| {
                snapshot.presentation.pending().is_some()
            })
            .await;
            let request = preparing.presentation.pending().unwrap();
            engine
                .commands
                .try_send(Command::TextViewport {
                    identity: request.identity,
                    viewport: crate::text_mode::backend::Viewport {
                        metrics: crate::text_mode::backend::Metrics {
                            columns: 130,
                            rows: 38,
                            cell_width: 18,
                            cell_height: 40,
                        },
                        scale_factor: 2.,
                        revision: 1,
                        geometry: Default::default(),
                        appearance: crate::text_mode::backend::Appearance {
                            system: None,
                            foreground: [255; 3],
                            background: [0; 3],
                        },
                    },
                })
                .unwrap();
            let text = wait("terminal frame", &mut updates, |snapshot| {
                snapshot.presentation.active() == Some(app::launch::WindowedMode::Text)
            })
            .await;
            assert_eq!(initial.generation, text.generation);
            assert!(text.text_frame.is_some());
            for code in [
                crossterm::event::KeyCode::Down,
                crossterm::event::KeyCode::Enter,
            ] {
                engine
                    .commands
                    .try_send(Command::TextInput {
                        identity: request.identity,
                        viewport_revision: None,
                        input: crate::text_mode::Input::Key(crossterm::event::KeyEvent::new(
                            code,
                            crossterm::event::KeyModifiers::NONE,
                        )),
                    })
                    .unwrap();
            }
            let _navigated = wait("artist albums", &mut updates, |snapshot| {
                snapshot.text_frame.as_ref().is_some_and(|frame| {
                    frame.frame.cells.first().is_some_and(|row| {
                        row.iter()
                            .map(|cell| cell.text.as_str())
                            .collect::<String>()
                            .contains("B Artist")
                    })
                })
            })
            .await;
            engine.commands.observe(request.identity);
            engine
                .commands
                .try_send(Command::Palette(PaletteCommandKind::SetApplicationMode(
                    app::launch::ApplicationMode::Gui,
                )))
                .unwrap();
            let preparing = wait("graphical transition", &mut updates, |snapshot| {
                snapshot
                    .presentation
                    .pending()
                    .is_some_and(|request| request.destination == app::launch::WindowedMode::Gui)
            })
            .await;
            engine
                .commands
                .try_send(Command::PresentationReady(
                    preparing.presentation.pending().unwrap(),
                ))
                .unwrap();
            let graphical = wait("restored columns", &mut updates, |snapshot| {
                snapshot.presentation.active() == Some(app::launch::WindowedMode::Gui)
                    && snapshot.columns.len() > 1
            })
            .await;
            assert_eq!(graphical.generation, initial.generation);
            assert_eq!(graphical.columns[0].rows[graphical.columns[0].selected].title, "B Artist");
            assert!(graphical.columns[1].rows.iter().any(|row| row.title.contains("B Album 1")));
            assert_eq!(graphical.playback_id, playback.playback_id);
            assert!(graphical.playing);
        });
    }

    #[test]
    fn header_close_cancels_the_retained_child_during_keyboard_inspection() {
        use app::state::{BrowseColumn, BrowseItem};
        let mut state = AppState::new();
        state.category_column_focused = false;
        state.artist_nav.columns = vec![
            BrowseColumn::new(
                "artists",
                ["A", "B"]
                    .into_iter()
                    .map(|name| BrowseItem::Artist {
                        key: name.into(),
                        title: name.into(),
                        thumb: None,
                        is_placeholder: false,
                    })
                    .collect(),
            ),
            BrowseColumn::new("albums A", vec![]),
        ];
        let retained = super::super::navigation::Presentation {
            columns: super::super::browser::columns(&state),
            ..Default::default()
        };
        let identity = retained.columns[1].identity.clone();
        state.artist_nav.columns[0].selected_index = 1;
        let mut inspection = super::super::navigation::Inspection::default();
        inspection.schedule(&mut state, vec![], std::time::Instant::now(), retained);
        state.artist_nav.columns.truncate(1);
        let generation = state.library_generation;
        assert!(inspection.pending_column().is_some());
        assert!(close_column(
            &mut state,
            &mut inspection,
            generation,
            1,
            &identity
        ));
        assert!(inspection.pending_column().is_none());
        assert_eq!(state.artist_nav.columns.len(), 1);
    }

    #[test]
    fn close_header_targets_its_column_and_rejects_stale_identity() {
        use app::state::BrowseColumn;
        let mut state = AppState::new();
        state.category_column_focused = false;
        state.artist_nav.columns = vec![
            BrowseColumn::new("artists", vec![]),
            BrowseColumn::new("albums", vec![]),
            BrowseColumn::new("tracks", vec![]),
        ];
        state.artist_nav.focused_column = 2;
        let generation = state.library_generation;
        let identity = super::super::browser::columns(&state)[1].identity.clone();
        let mut inspection = super::super::navigation::Inspection::default();
        assert!(!close_column(
            &mut state,
            &mut inspection,
            generation + 1,
            1,
            &identity
        ));
        assert!(!close_column(
            &mut state,
            &mut inspection,
            generation,
            1,
            "other-column"
        ));
        assert_eq!(state.artist_nav.columns.len(), 3);
        assert!(close_column(
            &mut state,
            &mut inspection,
            generation,
            1,
            &identity
        ));
        assert_eq!(state.artist_nav.columns.len(), 1);
        assert_eq!(state.artist_nav.focused_column, 0);
    }

    async fn wait_for_sidebar(
        updates: &mut watch::Receiver<Snapshot>,
        predicate: impl Fn(&Snapshot) -> bool,
    ) -> Snapshot {
        let result = tokio::time::timeout(std::time::Duration::from_secs(12), async {
            loop {
                let snapshot = updates.borrow().clone();
                if predicate(&snapshot) {
                    return snapshot;
                }
                updates.changed().await.unwrap();
            }
        })
        .await;
        result.unwrap_or_else(|_| {
            let snapshot = updates.borrow();
            panic!(
                "Sidebar did not load: section={}, status={}, loading={:?}, columns={:?}",
                snapshot.section,
                snapshot.status,
                snapshot.loading,
                snapshot
                    .columns
                    .iter()
                    .map(|column| (&column.title, column.rows.len(), column.hidden))
                    .collect::<Vec<_>>()
            );
        })
    }

    #[test]
    fn queue_sheet_keeps_the_sidebar_destination_on_dismissal() {
        let engine = Engine::start_mode(
            true,
            app::launch::Mode::Windowed(app::launch::WindowedMode::Gui),
        )
        .unwrap();
        tokio::runtime::Runtime::new().unwrap().block_on(async {
            let mut updates = engine.snapshot.clone();
            let library = wait_for_sidebar(&mut updates, |s| {
                s.sidebar
                    .iter()
                    .any(|row| row.header && row.label == "Albums")
            })
            .await;
            #[cfg(target_os = "macos")]
            {
                assert!(!library.queue_open);
                engine
                    .commands
                    .try_send(Command::Action(
                        app::action::QueueAction::EnqueueTrack(Box::default()).into(),
                    ))
                    .unwrap();
                wait_for_sidebar(&mut updates, |s| s.queue_open).await;
                engine.commands.try_send(Command::ToggleQueue).unwrap();
                wait_for_sidebar(&mut updates, |s| !s.queue_open).await;
            }
            engine.commands.try_send(Command::ToggleQueue).unwrap();
            let toggled =
                wait_for_sidebar(&mut updates, |s| s.queue_open != library.queue_open).await;
            assert_eq!(
                toggled.player_reveal_generation,
                library.player_reveal_generation
            );
            if !toggled.queue_open {
                engine.commands.try_send(Command::ToggleQueue).unwrap();
            }
            let player = wait_for_sidebar(&mut updates, |s| s.queue_open).await;
            engine
                .commands
                .try_send(Command::Palette(PaletteCommandKind::GotoNowPlaying))
                .unwrap();
            let raised = wait_for_sidebar(&mut updates, |s| {
                s.player_reveal_generation != player.player_reveal_generation
            })
            .await;
            assert_eq!(Some(raised.sheet_browser), player.sidebar_visible);
            engine
                .commands
                .try_send(Command::SidebarGroup {
                    generation: player.generation,
                    title: "Albums".into(),
                })
                .unwrap();
            let albums = wait_for_sidebar(&mut updates, |s| {
                s.sheet_browser && s.workspace_title.as_deref() == Some("Albums")
            })
            .await;
            for expanded in [false, true] {
                engine
                    .commands
                    .try_send(Command::Action(
                        app::action::NavigationAction::ToggleSidebar.into(),
                    ))
                    .unwrap();
                let toggled = wait_for_sidebar(&mut updates, |s| s.sheet_browser == expanded).await;
                assert!(toggled.queue_open);
                assert_eq!(
                    toggled.presentation.workspace(),
                    Some(if expanded {
                        app::windowed_presentation::Workspace::Library
                    } else {
                        app::windowed_presentation::Workspace::NowPlaying
                    })
                );
                assert_eq!(toggled.workspace_title, albums.workspace_title);
            }
            engine
                .commands
                .try_send(Command::Palette(PaletteCommandKind::GotoLibrary))
                .unwrap();
            let restored = wait_for_sidebar(&mut updates, |s| {
                !s.sheet_browser && s.library_reveal_generation != albums.library_reveal_generation
            })
            .await;
            assert_eq!(restored.workspace_title, albums.workspace_title);
        });
    }
    #[test]
    #[ignore = "requires an isolated XDG profile and the loopback desktop catalog fixture"]
    fn actor_leaves_audio_player_for_sidebar_destinations() {
        use app::state::LibraryRoot;
        assert!(
            std::env::var("PRESA_ACTOR_FIXTURE_URL")
                .unwrap()
                .starts_with("http://127.0.0.1:")
        );
        let engine = Engine::start(true).unwrap();
        tokio::runtime::Runtime::new().unwrap().block_on(async {
            let mut updates = engine.snapshot.clone();
            let catalog = wait_for_sidebar(&mut updates, |s| {
                s.sidebar.iter().any(|r| r.playlist_key.is_some())
            })
            .await;
            let targets: Vec<_> = catalog
                .sidebar
                .iter()
                .filter(|r| r.library_root != Some(LibraryRoot::Mp3Players) && !r.header)
                .map(|r| r.label.clone())
                .collect();
            for label in targets {
                for (destination, showing_player) in [
                    (LibraryRoot::Mp3Players.label(), true),
                    (label.as_str(), false),
                ] {
                    eprintln!("Opening {destination}");
                    let current = updates.borrow().clone();
                    let index = current
                        .sidebar
                        .iter()
                        .position(|r| !r.header && r.label == destination)
                        .unwrap();
                    engine
                        .commands
                        .try_send(Command::SidebarOpen {
                            generation: current.generation,
                            index,
                        })
                        .unwrap();
                    wait_for_sidebar(&mut updates, |s| {
                        s.player_sync.visible == showing_player
                            && if destination == crate::audiomuse::Feature::Lyrics.label() {
                                s.surface.is_some()
                            } else {
                                s.sidebar.iter().any(|r| r.label == destination && r.active)
                            }
                    })
                    .await;
                }
            }
        });
    }
    #[test]
    #[ignore = "requires an isolated XDG profile and the loopback desktop catalog fixture"]
    fn actor_sidebar_destinations_load_during_slow_similarity_requests() {
        assert!(
            std::env::var("PRESA_ACTOR_FIXTURE_URL")
                .unwrap()
                .starts_with("http://127.0.0.1:")
        );
        let engine = Engine::start(true).unwrap();
        let runtime = tokio::runtime::Runtime::new().unwrap();
        runtime.block_on(async {
            let mut updates = engine.snapshot.clone();
            wait_for_sidebar(&mut updates, |snapshot| {
                snapshot
                    .sidebar
                    .iter()
                    .any(|row| row.playlist_key.is_some())
            })
            .await;
            for root in [
                app::state::LibraryRoot::Albums,
                app::state::LibraryRoot::Tracks,
                app::state::LibraryRoot::Artists,
            ] {
                let current = updates.borrow().clone();
                let index = current
                    .sidebar
                    .iter()
                    .position(|row| row.library_root == Some(root))
                    .unwrap();
                engine
                    .commands
                    .try_send(Command::SidebarOpen {
                        generation: current.generation,
                        index,
                    })
                    .unwrap();
                let kind = match root {
                    app::state::LibraryRoot::Albums => super::super::browser::Kind::Album,
                    app::state::LibraryRoot::Tracks => super::super::browser::Kind::Track,
                    _ => super::super::browser::Kind::Artist,
                };
                wait_for_sidebar(&mut updates, |snapshot| {
                    !snapshot.player_sync.visible
                        && snapshot
                            .columns
                            .iter()
                            .filter(|column| !column.hidden)
                            .any(|column| column.rows.iter().any(|row| row.kind == kind))
                })
                .await;
            }
            let current = updates.borrow().clone();
            let index = current
                .sidebar
                .iter()
                .position(|row| row.playlist_key.is_some())
                .unwrap();
            engine
                .commands
                .try_send(Command::SidebarOpen {
                    generation: current.generation,
                    index,
                })
                .unwrap();
            wait_for_sidebar(&mut updates, |snapshot| {
                snapshot.section == "Playlists"
                    && snapshot
                        .columns
                        .iter()
                        .filter(|column| !column.hidden)
                        .any(|column| {
                            column
                                .rows
                                .iter()
                                .any(|row| row.kind == super::super::browser::Kind::Track)
                        })
            })
            .await;
            let current = updates.borrow().clone();
            let index = current
                .sidebar
                .iter()
                .position(|row| row.library_root == Some(app::state::LibraryRoot::Artists))
                .unwrap();
            let track = current
                .columns
                .iter()
                .enumerate()
                .find_map(|(column_index, column)| {
                    if column.hidden {
                        return None;
                    }
                    let row = column
                        .rows
                        .iter()
                        .position(|row| row.kind == super::super::browser::Kind::Track)?;
                    column.target(current.generation, column_index, row)
                })
                .unwrap();
            engine
                .commands
                .try_send(Command::Select {
                    target: track,
                    mode: super::super::browser::Selection::Single,
                    origin: super::super::browser::Origin::Pointer,
                    intent: super::super::browser::Intent::Focus,
                })
                .unwrap();
            engine
                .commands
                .try_send(Command::Action(
                    app::action::BrowseAction::OpenTrackDetails.into(),
                ))
                .unwrap();
            wait_for_sidebar(&mut updates, |snapshot| {
                snapshot.loading.as_deref() == Some("Loading similar tracks…")
            })
            .await;
            let started = std::time::Instant::now();
            engine
                .commands
                .try_send(Command::SidebarOpen {
                    generation: current.generation,
                    index,
                })
                .unwrap();
            wait_for_sidebar(&mut updates, |snapshot| {
                snapshot.columns.first().is_some_and(|column| {
                    column
                        .rows
                        .iter()
                        .any(|row| row.kind == super::super::browser::Kind::Artist)
                })
            })
            .await;
            assert!(started.elapsed() < std::time::Duration::from_secs(2));
        });
    }

    #[test]
    fn album_grid_arrows_select_and_return_opens_the_selected_group() {
        use crate::library::models::Track;
        use app::state::{BrowseCategory, BrowseColumn, BrowseItem, LibraryRoot};
        let mut state = AppState::new();
        state.view = app::View::Browse;
        let tracks = (0..5)
            .map(|i| Track {
                rating_key: format!("track-{i}"),
                parent_rating_key: Some(format!("album-{i}")),
                parent_title: Some(format!("Album {i}")),
                ..Default::default()
            })
            .collect::<Vec<_>>();
        let mut group = BrowseColumn::new_with_tracks(
            "Grouped albums",
            BrowseItem::from_tracks(&tracks),
            tracks,
        );
        group.group_by_album();
        state.desktop_library_root = LibraryRoot::Downloads;
        state.downloads.group_by_album = true;
        state.artist_nav.columns = vec![group.clone()];
        assert!(app::view_options::library_grid(&state, 0));
        move_album_grid(&mut state, 0, 1, 0, 2);
        assert!(
            matches!(activate(&mut state,false).as_slice(),[Action::Miller(app::action::MillerAction::LoadAlbumTracksForMiller{album_key,replace_child:false})] if album_key=="album-1")
        );
        state.browse_category = BrowseCategory::Playlists;
        state.playlist_nav.columns = vec![BrowseColumn::new("Playlists", vec![]), group];
        state.playlist_nav.focused_column = 1;
        assert!(app::view_options::library_grid(&state, 1));
        for (x, y, index) in [(1, 0, 1), (0, 1, 3), (-1, 0, 2), (0, 1, 4)] {
            move_album_grid(&mut state, 1, x, y, 2);
            assert_eq!(state.playlist_nav.columns[1].selected_index, index);
            assert_eq!(state.playlist_nav.columns.len(), 2);
        }
        assert!(activate(&mut state, false).is_empty());
        assert_eq!(state.playlist_nav.focused_column, 2);
        assert_eq!(
            state.playlist_nav.columns[2].tracks[0].rating_key,
            "track-4"
        );
        assert!(state.queue.tracks.is_empty());
    }

    #[test]
    fn random_album_click_requests_child_without_closing_existing_column() {
        use super::super::browser::{Intent, Selection};
        use app::state::{BrowseColumn, BrowseItem};
        let mut state = AppState::new();
        state.view = app::View::Browse;
        state.sources.nav_collection =
            Some(app::sources::navidrome::commands::CollectionKind::RandomAlbums);
        state.artist_nav.columns = vec![BrowseColumn::new(
            "Random albums",
            (0..2)
                .map(|i| BrowseItem::Album {
                    key: format!("album-{i}"),
                    title: format!("Album {i}"),
                    year: None,
                    artist: String::new(),
                    thumb: None,
                    is_placeholder: false,
                })
                .collect(),
        )];
        for existing in [false, true] {
            if existing {
                state
                    .artist_nav
                    .columns
                    .push(BrowseColumn::new("Old album", vec![]));
            }
            let row = usize::from(existing);
            let target = super::super::browser::columns(&state)[0]
                .target(state.library_generation, 0, row)
                .unwrap();
            let actions = select_target(&mut state, &target, Selection::Single, Intent::Inspect);
            assert!(
                matches!(actions.as_slice(), [Action::Miller(app::action::MillerAction::LoadAlbumTracksForMiller { album_key, replace_child: true })] if album_key == &target.key)
            );
            assert_eq!(state.artist_nav.focused_column, 0);
            show_requested_album(&mut state, &actions);
            assert_eq!(state.artist_nav.columns.len(), 2);
            assert!(
                matches!(&state.artist_nav.columns[1].play_all_row, Some(app::state::PlayAllRow::Album { rating_key, .. }) if rating_key == &target.key)
            );
        }
    }

    #[test]
    fn album_arrows_ignore_unrelated_workflow_and_terminal_detail_focus() {
        use app::state::{BrowseColumn, BrowseItem};
        let mut state = AppState::new();
        state.view = app::View::Browse;
        state.browse_category = app::BrowseCategory::Library;
        state.artist_nav.columns = vec![BrowseColumn::new(
            "Albums",
            (0..3)
                .map(|i| BrowseItem::Album {
                    key: i.to_string(),
                    title: format!("Album {i}"),
                    year: None,
                    artist: String::new(),
                    thumb: None,
                    is_placeholder: false,
                })
                .collect(),
        )];
        state.track_pane_focused = true;
        state.category_column_focused = true;
        let key = crossterm::event::KeyEvent::new(
            crossterm::event::KeyCode::Down,
            crossterm::event::KeyModifiers::NONE,
        );
        app::handlers::key_input::handle_column_navigation(key, &mut state);
        assert_eq!(state.artist_nav.columns[0].selected_index, 1);
        assert!(!state.track_pane_focused);
        assert!(!state.category_column_focused);
        assert!(state.queue.tracks.is_empty());
    }

    #[test]
    fn album_info_keyboard_entry_keeps_tracks_playback_and_raw_targets_distinct() {
        use app::state::{BrowseColumn, BrowseItem, ColumnHeaderSelection, PlayAllRow};
        use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
        let mut state = AppState::new();
        state.desktop_frontend = true;
        state.track_pane_open = true;
        state.view = app::View::Browse;
        state.category_column_focused = false;
        state.focus = app::state::Focus::Right;
        let tracks: Vec<_> = (0..2)
            .map(|i| crate::library::models::Track {
                rating_key: format!("track-{i}"),
                title: format!("Track {i}"),
                parent_rating_key: Some("album".into()),
                parent_title: Some("Album".into()),
                ..Default::default()
            })
            .collect();
        let mut column =
            BrowseColumn::new_with_tracks("Album", BrowseItem::from_tracks(&tracks), tracks);
        column.play_all_row = Some(PlayAllRow::Album {
            rating_key: "album".into(),
            title: "Album".into(),
        });
        state.artist_nav.columns = vec![
            BrowseColumn::new(
                "Albums",
                vec![BrowseItem::Album {
                    key: "album".into(),
                    title: "Album".into(),
                    artist: "Artist".into(),
                    year: None,
                    thumb: None,
                    is_placeholder: false,
                }],
            ),
            column,
        ];
        assert!(super::super::catalog::preview(&state).is_none());
        focus_browse_column(&mut state, 1);
        assert!(album_info_selected(&state));
        assert_eq!(
            super::super::catalog::preview(&state).unwrap().title,
            "Album"
        );
        assert!(activate(&mut state, false).is_empty());
        assert!(state.popups.take_text().is_some());
        for expected in [0, 1] {
            focus_browse_column(&mut state, 1);
            let actions = app::handlers::key_input::handle_key(
                KeyEvent::new(KeyCode::Down, KeyModifiers::NONE),
                &mut state,
                &Default::default(),
            );
            assert!(actions.is_empty());
            let c = state.artist_nav.focused().unwrap();
            assert_eq!(c.selected_index, expected);
            assert_eq!(c.header_selection, ColumnHeaderSelection::Items);
            assert_eq!(
                super::super::catalog::preview(&state).unwrap().title,
                format!("Track {expected}")
            );
        }
        select_album_info(&mut state, 1);
        let snapshot = Snapshot {
            columns: super::super::browser::columns(&state),
            focused_column: 1,
            ..Default::default()
        };
        assert_eq!(super::super::filter::album_info_index(&snapshot, 1), None);
        assert_eq!(super::super::filter::row(&snapshot, 1, 0), Some(0));
        assert!(state.queue.tracks.is_empty());
        assert!(album_info_selected(&state));
    }
    #[tokio::test]
    async fn dismissing_a_temporary_reader_restores_the_library_view() {
        let mut state = AppState::new();
        state.view = app::View::Help;
        state.previous_view = Some(app::View::Browse);
        state.palette.player_context = true;
        let mut config = crate::config::Config::default();
        let actions = apply_surface_operation(
            super::super::surface::Operation::Key(crossterm::event::KeyCode::Esc),
            &mut state,
            &mut config,
        );
        let mut audio = crate::audio::AudioPlayer::new_without_audio();
        let (events, _) = tokio::sync::mpsc::channel(8);
        for action in actions {
            app::dispatch::dispatch_action(action, &mut state, &mut audio, &mut config, &events)
                .await
                .unwrap();
        }
        assert_eq!(state.view, app::View::Browse);
    }
    #[test]
    fn player_tabs_and_expansion_leave_library_navigation_independent() {
        use app::state::{DesktopFullscreenView as FullscreenView, VisualizerTab};
        let mut state = AppState::new();
        state.view = app::View::Browse;
        state.desktop_player_visible = true;
        select_player_mode(&mut state, 2);
        assert_eq!(state.visualizer_tab, VisualizerTab::Spectrum);
        assert_eq!(state.desktop_player_fullscreen, FullscreenView::Closed);
        state.desktop_player_fullscreen = FullscreenView::Artwork;
        state.set_view(app::View::Search);
        let model = super::super::player_model::project(&state, &mut Default::default());
        assert!(model.fullscreen);
        assert_eq!(model.mode, 0);
        select_player_mode(&mut state, 6);
        assert_eq!(state.view, app::View::Search);
        assert_eq!(state.desktop_player_fullscreen, FullscreenView::Visualizer);
        assert_eq!(state.fullscreen, app::state::FullscreenView::Closed);
        assert_eq!(state.visualizer_tab, VisualizerTab::Meters);
        select_player_mode(&mut state, 7);
        assert_eq!(
            super::super::player_model::project(&state, &mut Default::default()).mode,
            6
        );
        assert_eq!(
            VisualizerTab::ALL.len(),
            6,
            "terminal and desktop share the measured visualizers"
        );
        select_player_mode(&mut state, 1);
        assert_eq!(
            super::super::player_model::project(&state, &mut Default::default()).mode,
            1
        );
    }
    #[test]
    fn queue_keyboard_and_palette_preserve_library_selection() {
        use crate::app::state::{BrowseColumn, BrowseItem};
        let mut state = AppState::new();
        state.view = app::View::Browse;
        state.category_column_focused = true;
        state.focus = app::state::Focus::Left;
        let track = |key: &str| crate::library::models::Track {
            rating_key: key.into(),
            title: key.into(),
            ..Default::default()
        };
        let library = vec![track("library")];
        state.artist_nav.columns = vec![BrowseColumn::new_with_tracks(
            "Tracks",
            BrowseItem::from_tracks(&library),
            library,
        )];
        state.queue.tracks = vec![track("queue-1"), track("queue-2")];
        queue_key(
            &mut state,
            crossterm::event::KeyEvent::new(
                crossterm::event::KeyCode::Down,
                crossterm::event::KeyModifiers::NONE,
            ),
            &Default::default(),
        );
        assert_eq!(state.view, app::View::Browse);
        assert_eq!(state.artist_nav.columns[0].selected_index, 0);
        assert_eq!(state.list_state.queue_index, 1);
        assert!(state.category_column_focused);
        assert_eq!(state.focus, app::state::Focus::Left);
        state.category_column_focused = false;
        state.palette.open = true;
        state.palette.player_context = true;
        assert_eq!(state.palette_target_track().unwrap().rating_key, "queue-2");
        state.palette.close();
        assert_eq!(state.palette_target_track().unwrap().rating_key, "library");
    }
    #[test]
    fn clicked_playlist_tracks_keep_keyboard_selection_in_the_clicked_column() {
        use super::super::browser::{Intent, Selection};
        use app::state::{BrowseCategory, BrowseColumn, BrowseItem};
        let mut state = AppState::new();
        state.view = app::View::Browse;
        state.browse_category = BrowseCategory::Playlists;
        let tracks: Vec<_> = (0..4)
            .map(|index| crate::library::models::Track {
                rating_key: format!("track-{index}"),
                title: format!("Track {index}"),
                ..Default::default()
            })
            .collect();
        state.playlist_nav.columns = vec![
            BrowseColumn::new("Playlists", vec![]),
            BrowseColumn::new_with_tracks("Playlist", BrowseItem::from_tracks(&tracks), tracks),
        ];
        state.playlist_nav.columns[1].header_selection = app::state::ColumnHeaderSelection::Play;
        let target = super::super::browser::columns(&state)[1]
            .target(state.library_generation, 1, 1)
            .unwrap();
        select_target(&mut state, &target, Selection::Single, Intent::Focus);
        let inspection = select_target(&mut state, &target, Selection::Single, Intent::Inspect);
        assert!(inspection.iter().any(|action| matches!(
            action,
            Action::Browse(app::action::BrowseAction::OpenTrackDetails)
        )));
        assert_eq!(state.playlist_nav.focused_column, 1);
        assert!(navigate_browser_rows(&mut state, 1).is_empty());
        assert_eq!(state.playlist_nav.columns[1].selected_index, 2);
        assert!(state.queue.tracks.is_empty());
        navigate_browser_rows(&mut state, -1);
        assert_eq!(state.playlist_nav.columns[1].selected_index, 1);
        assert!(
            matches!(activate(&mut state,false).as_slice(),[Action::Queue(app::action::QueueAction::PlayTrack(track))] if track.rating_key=="track-1")
        );
        assert!(
            matches!(activate(&mut state,true).as_slice(),[Action::Queue(app::action::QueueAction::PlayTracksNow(tracks))] if tracks.len()==3)
        );
        let extended = super::super::browser::columns(&state)[1]
            .target(state.library_generation, 1, 3)
            .unwrap();
        select_target(&mut state, &extended, Selection::Extend, Intent::Focus);
        select_target(&mut state, &target, Selection::Context, Intent::Focus);
        let actions = select_target(
            &mut state,
            &target,
            Selection::Context,
            Intent::AddTracksToPlaylist,
        );
        assert!(
            matches!(&actions[..],[Action::Source(app::sources::SourceAction::Navidrome(command))] if matches!(command.as_ref(),app::sources::navidrome::NavAction::Command(app::sources::navidrome::commands::Command::ChoosePlaylist(app::sources::navidrome::playlist_edit::Addition::Tracks(ids))) if ids.as_ref()==["track-1","track-2","track-3"]))
        );
    }
    #[test]
    fn enter_and_command_enter_play_distinct_ranges_and_reject_stale_targets() {
        use super::super::browser::{Intent, Selection};
        use app::state::{BrowseColumn, BrowseItem};
        let mut state = AppState::new();
        state.view = app::View::Browse;
        let tracks: Vec<crate::library::models::Track> = (0..3)
            .map(|index| crate::library::models::Track {
                rating_key: format!("track-{index}"),
                title: format!("Track {index}"),
                ..Default::default()
            })
            .collect();
        state.artist_nav.columns = vec![BrowseColumn::new_with_tracks(
            "Tracks",
            BrowseItem::from_tracks(&tracks),
            tracks,
        )];
        let target = super::super::browser::columns(&state)[0]
            .target(state.library_generation, 0, 1)
            .unwrap();
        assert!(
            matches!(select_target(&mut state, &target, Selection::Single, Intent::Play).as_slice(),
            [Action::Queue(app::action::QueueAction::PlayTrack(track))] if track.rating_key == "track-1")
        );
        assert!(matches!(activate(&mut state, true).as_slice(),
            [Action::Queue(app::action::QueueAction::PlayTracksNow(tracks))] if tracks.iter().map(|t| t.rating_key.as_str()).collect::<Vec<_>>() == ["track-1", "track-2"]));
        state.library_generation += 1;
        assert!(
            select_target(
                &mut state,
                &target,
                Selection::Single,
                Intent::PlayFollowing
            )
            .is_empty()
        );
    }

    #[test]
    fn download_context_removes_clicked_copy_and_rejects_stale_targets() {
        use super::super::browser::{Intent, Selection};
        use crate::services::downloads::{Entry, Store};
        use app::state::{BrowseColumn, BrowseItem, LibraryRoot};
        let mut state = AppState::new();
        state.view = app::View::Browse;
        state.desktop_library_root = LibraryRoot::Downloads;
        let tracks: Vec<_> = ["A.wav", "B.wav"]
            .into_iter()
            .map(|name| crate::library::models::Track::from_folder("fixture", name))
            .collect();
        for track in &tracks {
            state.downloads.store.insert_entry(
                Store::id("fixture", track),
                Entry {
                    library: "fixture".into(),
                    library_name: "Fixture".into(),
                    track: track.clone(),
                    bytes: 12,
                    artwork: false,
                },
            );
        }
        state.artist_nav.columns = vec![BrowseColumn::new_with_tracks(
            "Downloads",
            BrowseItem::from_tracks(&tracks),
            tracks.clone(),
        )];
        let column = super::super::browser::columns(&state).remove(0);
        assert_eq!(column.rows[1].download_action, Some("Remove Download"));
        let target = column.target(state.library_generation, 0, 1).unwrap();
        let second = Store::id("fixture", &tracks[1]);
        assert!(
            matches!(select_target(&mut state,&target,Selection::Context,Intent::ManageDownload).as_slice(),
            [Action::System(app::action::SystemAction::Downloads(app::downloads::Command::Remove(id)))] if id == &second)
        );
        state.downloads.store.remove_entry(&second);
        assert!(
            select_target(
                &mut state,
                &target,
                Selection::Context,
                Intent::ManageDownload
            )
            .is_empty()
        );
        assert!(
            state
                .downloads
                .store
                .entries()
                .contains_key(&Store::id("fixture", &tracks[0]))
        );
    }

    #[test]
    fn pending_download_target_cancels_without_playing_and_rejects_stale_rows() {
        use super::super::browser::{Intent, Selection};
        use app::state::{BrowseColumn, BrowseItem};
        let mut state = AppState::new();
        state.view = app::View::Browse;
        let track = crate::library::models::Track::from_folder("fixture", "song.wav");
        let mut items = BrowseItem::from_tracks(std::slice::from_ref(&track));
        if let BrowseItem::Track { download_id, .. } = &mut items[0] {
            *download_id = Some("transfer".into());
        }
        state.artist_nav.columns = vec![BrowseColumn::new_with_tracks(
            "Downloads",
            items,
            vec![track],
        )];
        let target = super::super::browser::columns(&state)[0]
            .target(state.library_generation, 0, 0)
            .unwrap();
        assert!(select_target(&mut state, &target, Selection::Single, Intent::Play).is_empty());
        assert!(
            matches!(select_target(&mut state, &target, Selection::Single, Intent::ManageDownload).as_slice(),
            [Action::System(app::action::SystemAction::Downloads(app::downloads::Command::Cancel(id)))] if id == "transfer")
        );
        if let BrowseItem::Track { download_id, .. } = &mut state.artist_nav.columns[0].items[0] {
            *download_id = None;
        }
        assert!(
            select_target(
                &mut state,
                &target,
                Selection::Single,
                Intent::ManageDownload
            )
            .is_empty()
        );
        state.view = app::View::Queue;
        state.queue.tracks = vec![crate::library::models::Track::from_folder(
            "fixture",
            "queued.wav",
        )];
        if let BrowseItem::Track { download_id, .. } = &mut state.artist_nav.columns[0].items[0] {
            *download_id = Some("transfer".into());
        }
        let target = super::super::browser::columns(&state)[0]
            .target(state.library_generation, 0, 0)
            .unwrap();
        assert!(!select_target(&mut state, &target, Selection::Single, Intent::Play).is_empty());
    }

    #[test]
    fn album_context_play_targets_clicked_row_and_rejects_stale_menu() {
        use super::super::browser::{Intent, Selection};
        use app::state::{BrowseColumn, BrowseItem};
        let mut state = AppState::new();
        state.view = app::View::Browse;
        state.artist_nav.columns = vec![BrowseColumn::new(
            "Albums",
            (0..2)
                .map(|index| BrowseItem::Album {
                    key: format!("album-{index}"),
                    title: format!("Album {index}"),
                    artist: "Artist".into(),
                    year: None,
                    thumb: None,
                    is_placeholder: false,
                })
                .collect(),
        )];
        let target = super::super::browser::columns(&state)[0]
            .target(state.library_generation, 0, 1)
            .unwrap();
        assert!(matches!(
            select_target(&mut state, &target, Selection::Context, Intent::Download).as_slice(),
            [Action::System(app::action::SystemAction::Downloads(app::downloads::Command::Album(key)))]
                if key == "album-1"
        ));
        assert_eq!(state.artist_nav.columns[0].selected_index, 0);
        assert!(select_target(&mut state, &target, Selection::Context, Intent::Focus).is_empty());
        assert!(state.queue.tracks.is_empty());
        assert_eq!(state.artist_nav.columns[0].selected_index, 1);
        assert!(
            matches!(select_target(&mut state, &target, Selection::Context, Intent::Play).as_slice(),
            [Action::Queue(app::action::QueueAction::PlayAlbumNow { rating_key, .. })] if rating_key == "album-1")
        );
        state.library_generation += 1;
        assert!(select_target(&mut state, &target, Selection::Context, Intent::Play).is_empty());
        assert!(
            select_target(&mut state, &target, Selection::Context, Intent::Download).is_empty()
        );
    }

    #[test]
    fn album_track_column_exposes_play_next_and_append() {
        use app::state::{BrowseColumn, PlayAllRow};
        let mut state = AppState::new();
        let mut tracks = BrowseColumn::new("tracks — Album", vec![]);
        tracks.play_all_row = Some(PlayAllRow::Album {
            rating_key: "album".into(),
            title: "Album".into(),
        });
        state.artist_nav.columns = vec![tracks];
        let columns = super::super::browser::columns(&state);
        assert_eq!(
            columns[0]
                .header_controls
                .iter()
                .map(|control| control.label.as_str())
                .collect::<Vec<_>>(),
            ["Play Album", "Play Album Next", "Add Album to Queue"]
        );
        assert!(state.artist_nav.columns[0].play_all_row.is_some());
    }

    #[test]
    fn now_playing_queue_keys_reorder_and_navigate_without_changing_workspace() {
        use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
        let mut state = AppState::new();
        state.view = app::View::NowPlaying;
        state.queue.tracks = vec![Default::default(), Default::default(), Default::default()];
        state.list_state.queue_index = 1;
        let actions = queue_key(
            &mut state,
            KeyEvent::new(KeyCode::Down, KeyModifiers::SHIFT),
            &Default::default(),
        );
        assert!(matches!(
            actions.as_slice(),
            [Action::Queue(app::action::QueueAction::MoveQueueTrackDown)]
        ));
        assert_eq!(state.view, app::View::NowPlaying);
        queue_key(
            &mut state,
            KeyEvent::new(KeyCode::Down, KeyModifiers::NONE),
            &Default::default(),
        );
        assert_eq!(state.list_state.queue_index, 2);
        assert_eq!(state.view, app::View::NowPlaying);
    }

    #[test]
    fn seek_rejects_stale_playback_and_bounds_valid_positions() {
        let mut state = AppState::new();
        state.playback.request_id = 42;
        state.playback.duration_ms = 100_000;
        assert!(seek_action(&state, 41, 0.5).is_none());
        assert!(seek_action(&state, 42, f32::NAN).is_none());
        assert!(matches!(
            seek_action(&state, 42, 0.5),
            Some(Action::Playback(crate::app::action::PlaybackAction::Seek(
                50_000
            )))
        ));
        assert!(matches!(
            seek_action(&state, 42, 2.),
            Some(Action::Playback(crate::app::action::PlaybackAction::Seek(
                100_000
            )))
        ));
        assert!(matches!(
            seek_action(&state, 42, -1.),
            Some(Action::Playback(crate::app::action::PlaybackAction::Seek(
                0
            )))
        ));
        state.playback.duration_ms = 0;
        assert!(seek_action(&state, 42, 0.5).is_none());
    }

    #[test]
    fn selecting_folder_navigates_without_playing() {
        let mut state = AppState::new();
        state.browse_category = app::BrowseCategory::Folders;
        let mut nav = FolderNavigationState::for_library("fixture".into());
        nav.columns.push(FolderColumn::new(
            None,
            "Music".into(),
            vec![FolderItem::folder("album".into(), "Album".into())],
        ));
        state.folder_state = Some(nav);
        let actions = select(&mut state, 0, 0, false);
        assert!(
            matches!(actions.as_slice(), [Action::Folders(app::action::FolderAction::NavigateIntoFolder { folder_key, .. })] if folder_key == "album")
        );
        assert!(state.queue.tracks.is_empty());
        assert_eq!(state.playback.status, app::PlayStatus::Stopped);
    }

    #[test]
    fn stale_row_does_not_change_selection() {
        let mut state = AppState::new();
        state.browse_category = app::BrowseCategory::Folders;
        state.folder_state = Some(FolderNavigationState::for_library("fixture".into()));
        assert!(select(&mut state, 99, 99, true).is_empty());
        assert!(state.queue.tracks.is_empty());
    }
    #[test]
    fn filtered_parent_does_not_block_child_selection_and_drilling() {
        use app::state::{BrowseColumn, BrowseItem, ListFilterResults};
        let mut state = AppState::new();
        state.view = app::View::Browse;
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
            BrowseColumn::new(
                "albums",
                ["first", "second"]
                    .into_iter()
                    .map(|key| BrowseItem::Album {
                        key: key.into(),
                        title: key.into(),
                        artist: "Artist".into(),
                        year: None,
                        thumb: None,
                        is_placeholder: false,
                    })
                    .collect(),
            ),
        ];
        state.artist_nav.focused_column = 1;
        state.list_filter.active = true;
        state.list_filter.column = 0;
        state.list_filter.category = app::BrowseCategory::Library;
        state.list_filter.query = "Artist".into();
        state.list_filter.results = Some(ListFilterResults {
            matched_indices: vec![0],
            total_matches: 1,
            has_more: false,
        });
        let actions = navigate_browser_rows(&mut state, 1);
        assert!(
            matches!(actions.as_slice(),[Action::Miller(app::action::MillerAction::LoadAlbumTracksForMiller {album_key,..})] if album_key == "second")
        );
        assert_eq!(state.artist_nav.focused_column, 1);
        assert_eq!(state.list_filter.query, "Artist");
        assert!(state.list_filter.active);
    }
}

#[cfg(all(test, feature = "desktop-tests"))]
mod playback_projection_tests {
    use super::*;
    #[test]
    fn passive_frames_reuse_catalog_and_artwork_and_sleep_when_idle() {
        let mut state = AppState::new();
        state.artwork.current_data = Some(vec![1, 2, 3]);
        let mut projection = super::super::player_model::Projection::default();
        let mut frame = Snapshot::default();
        assert!(frame.refresh_playback(&state, &mut projection, None));
        let artwork = frame.player.artwork.clone().unwrap();
        assert!(!frame.refresh_playback(&state, &mut projection, None));
        assert!(std::sync::Arc::ptr_eq(
            &artwork,
            frame.player.artwork.as_ref().unwrap()
        ));
        state.playback.status = app::PlayStatus::Playing;
        state.playback.position_ms = 12_345;
        assert!(frame.refresh_playback(&state, &mut projection, None));
        assert_eq!(frame.position_ms, 12_345);
        state.playback.status = app::PlayStatus::Paused;
        assert!(frame.refresh_playback(&state, &mut projection, None));
        assert!(!frame.playing);
        state.set_status("Ready".into());
        assert!(frame.refresh_playback(&state, &mut projection, None));
        assert_eq!(frame.status, "Ready");
    }
}
