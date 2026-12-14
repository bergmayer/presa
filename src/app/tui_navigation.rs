//! Terminal pane traversal over the visible workspace and shared navigation actions.
use super::{Action, AppState, state::*};
#[cfg(feature = "terminal-ui")]
use crossterm::event::KeyCode;

#[derive(Clone, Copy, PartialEq, Eq)]
#[cfg(feature = "terminal-ui")]
enum Pane {
    Description,
    DescriptionSubmit,
    Artists,
    Sidebar,
    Column(usize),
    Alphabet(usize),
    Track,
    Related,
    Button(LibraryButton),
    Artwork,
    Visualizer,
    Queue,
    Rail,
    Transport,
    Footer,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SidebarButton {
    Toggle,
    Back,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LibraryButton {
    CloseTrack,
    CloseRelated,
}

#[cfg(feature = "terminal-ui")]
impl LibraryButton {
    pub(crate) fn area(
        self,
        regions: &super::presentation::HitRegions,
    ) -> Option<ratatui::layout::Rect> {
        match self {
            Self::CloseTrack => regions.track_pane.as_ref()?.close_x,
            Self::CloseRelated => regions.sonic_details.as_ref()?.close_x,
        }
    }

    pub(crate) fn activate(self, state: &mut AppState) -> Vec<Action> {
        state.tui_library_button = None;
        match self {
            Self::CloseTrack => {
                state.sonic_details = None;
                state.track_pane_open = false;
                state.track_pane_focused = false;
                state.track_pane_index = 0;
                focus_root_after_close(state);
                vec![]
            }
            Self::CloseRelated => {
                state.sonic_details = None;
                state.track_pane_focused = true;
                vec![]
            }
        }
    }
}

/// Owner of the close button while a terminal overlay has keyboard focus.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Overlay {
    Palette,
    Modal(std::mem::Discriminant<Modal>),
    View(View),
    Fullscreen,
}

#[cfg(feature = "terminal-ui")]
impl Overlay {
    pub(crate) fn current(state: &AppState) -> Option<Self> {
        if state.palette.open {
            Some(Self::Palette)
        } else if !matches!(state.popups.modal(), Modal::Closed)
            && !super::radio_navigation::inline_input(state)
        {
            Some(Self::Modal(std::mem::discriminant(state.popups.modal())))
        } else if state.fullscreen.is_open() {
            Some(Self::Fullscreen)
        } else if matches!(
            state.view,
            View::Settings | View::Similar | View::Related | View::Search | View::Help
        ) {
            Some(Self::View(state.view))
        } else {
            None
        }
    }

    pub(crate) fn at_top(self, state: &AppState) -> bool {
        use super::sources::dialogs::Dialog;
        match self {
            Self::Palette => state.palette.selected == 0,
            Self::Fullscreen => true,
            Self::View(View::Settings) => {
                state.settings_state.focus == SettingsFocus::Sections
                    && state.settings_state.category_index() == 0
            }
            Self::View(View::Help) => state.help_scroll == 0,
            Self::View(View::Similar) => state.list_state.similar_index == 0,
            Self::View(View::Related) => state.list_state.related_index == 0,
            Self::View(View::Search) => state.search.focus == SearchFocus::Input,
            Self::View(_) => false,
            Self::Modal(_) => match state.popups.modal() {
                Modal::Input(_) | Modal::Confirmation { .. } => true,
                Modal::Closed => false,
                Modal::Library(dialog) => match dialog.as_ref() {
                    Dialog::Add { selected } => *selected == 0,
                    Dialog::Library(options) => options.selected == 0,
                    Dialog::Navidrome(form) => form.focus == 0,
                    Dialog::Webdav(form) => form.focus == 0,
                    Dialog::Local(form) => form.focus == 0,
                    Dialog::AudioMuse(form) => form.focus == 0,
                },
                Modal::Lyrics(panel) => panel.scroll == 0,
                Modal::Text(panel) => panel.scroll == 0,
                Modal::ArtistBio(panel) => !panel.google_focused && panel.scroll == 0,
                Modal::Sort(panel) => panel.selected_index == 0,
                Modal::ArtistRadioPicker(panel) => {
                    !panel.launch_focused && panel.focus == SearchFocus::Input
                }
                Modal::AdventureLauncher(panel) => panel.focus == SearchFocus::Input,
                Modal::LibraryPicker => state.popups.library_picker_index == 0,
                Modal::Search => state.search.focus == SearchFocus::Input,
            },
        }
    }
}

#[cfg(feature = "terminal-ui")]
impl Pane {
    fn library(self) -> bool {
        matches!(
            self,
            Self::Sidebar
                | Self::Column(_)
                | Self::Alphabet(_)
                | Self::Track
                | Self::Related
                | Self::Button(_)
                | Self::Artists
                | Self::Description
                | Self::DescriptionSubmit
        )
    }
}

#[cfg(feature = "terminal-ui")]
pub(crate) fn sidebar_key(state: &mut AppState, key: KeyCode) -> Option<Vec<Action>> {
    use super::action::NavigationAction;
    if state.hit_regions.sidebar_toggle.is_none() {
        state.tui_sidebar_header = None;
        return None;
    }
    let Some(button) = state.tui_sidebar_header else {
        let first_root = state.category_column_focused && state.category_column_index == 0;
        let sheet_heading = state.tui_player_raised()
            && (state.tui_column_header.is_some()
                || state
                    .tui_sidebar_group
                    .as_ref()
                    .is_some_and(|(_, index)| *index == 0)
                || (super::radio_navigation::visible(state)
                    && !state.track_pane_focused
                    && state
                        .station_nav
                        .columns
                        .get(state.station_nav.focused_column)
                        .is_some_and(|col| col.selected_index == 0)));
        if key == KeyCode::Up && (first_root || sheet_heading) {
            state.tui_sidebar_header = Some(SidebarButton::Toggle);
            return Some(vec![]);
        }
        return None;
    };
    let back = state.hit_regions.sidebar_back.is_some()
        && (state.tui_player_raised() || state.jump_history.head().is_some());
    match key {
        KeyCode::Enter => {
            return Some(match button {
                SidebarButton::Toggle => vec![NavigationAction::ToggleSidebar.into()],
                SidebarButton::Back if back => vec![NavigationAction::Back.into()],
                SidebarButton::Back => vec![],
            });
        }
        KeyCode::Right if button == SidebarButton::Toggle && back => {
            state.tui_sidebar_header = Some(SidebarButton::Back)
        }
        KeyCode::Left if button == SidebarButton::Back => {
            state.tui_sidebar_header = Some(SidebarButton::Toggle)
        }
        KeyCode::Left | KeyCode::Right => library_step(state, key == KeyCode::Left),
        KeyCode::Up => {}
        KeyCode::Down | KeyCode::Esc => state.tui_sidebar_header = None,
        _ => {
            state.tui_sidebar_header = None;
            return None;
        }
    }
    Some(vec![])
}

/// Step to the parent in the single-column Library or dismiss the player at the root.
pub fn sheet_back(state: &mut AppState) -> Vec<Action> {
    if !state.tui_sidebar_visible || state.category_column_focused {
        return vec![super::action::NavigationAction::SetView(View::Browse).into()];
    }
    state.set_view(View::Browse);
    state.tui_browsing_player = true;
    if state.desktop_library_root == LibraryRoot::Radio && state.station_nav.can_go_left() {
        return vec![super::action::RadioAction::NavigateStationsBack.into()];
    }
    if state.track_pane_focused
        || state
            .browse_nav()
            .is_some_and(|n| n.focused_column > state.browse_column_offset())
        || (state.browse_category == BrowseCategory::Folders
            && state
                .folder_state
                .as_ref()
                .is_some_and(|n| n.focused_column > 0))
    {
        super::browse_drill::close_focused_browse_column(state);
    } else {
        state.tui_sidebar_group = None;
        state.focus_category_column();
    }
    vec![]
}

pub fn focus_root_after_close(state: &mut AppState) {
    if state.tui_player_raised() {
        state.tui_sidebar_group = None;
        state.focus_category_column();
    }
}

/// Whether Describe Music owns the library workspace.
pub fn describing(state: &AppState) -> bool {
    state.view == View::Browse
        && state.sources.nav_collection
            == Some(
                super::sources::navidrome::commands::CollectionKind::AudioMuse(
                    crate::audiomuse::Feature::Describe,
                ),
            )
}

/// Traverse panes without changing the workspace, selection or playback.
#[cfg(feature = "terminal-ui")]
pub fn traverse(state: &mut AppState, backwards: bool) {
    move_focus(state, backwards, false);
}

/// Walk across controls within the Library without leaving its pane.
#[cfg(feature = "terminal-ui")]
pub(crate) fn library_step(state: &mut AppState, backwards: bool) {
    move_focus(state, backwards, true);
}

#[cfg(feature = "terminal-ui")]
fn move_focus(state: &mut AppState, backwards: bool, within_library: bool) {
    let workspace = if state.view == View::Queue {
        state.tui_queue_workspace.view()
    } else {
        state.view
    };
    let mut panes = Vec::new();
    let sheet = state.tui_player_raised();
    if sheet {
        if state.tui_sidebar_visible || cfg!(target_os = "macos") {
            let pane = if state.tui_sidebar_visible
                && !state.category_column_focused
                && state
                    .hit_regions
                    .miller_columns
                    .as_ref()
                    .is_some_and(|r| !r.columns.is_empty())
            {
                Pane::Column(state.browse_nav().map_or(0, |nav| nav.focused_column))
            } else {
                Pane::Sidebar
            };
            panes.push(pane);
        }
        panes.extend([Pane::Artwork, Pane::Visualizer]);
    } else if workspace == View::Browse {
        if state.tui_sidebar_visible || cfg!(target_os = "macos") {
            panes.push(Pane::Sidebar);
        }
        if describing(state) {
            panes.extend([Pane::Description, Pane::DescriptionSubmit]);
        }
        if state.tui_sidebar_group.is_some() {
            panes.push(Pane::Column(0));
        } else if super::radio_navigation::visible(state) {
            panes.extend((0..state.station_nav.columns.len()).map(Pane::Column));
        } else {
            let columns = state.browse_nav().map_or_else(
                || {
                    0..state
                        .folder_state
                        .as_ref()
                        .map_or(0, |nav| nav.columns.len())
                },
                |nav| state.browse_column_offset()..nav.columns.len(),
            );
            for index in columns {
                panes.push(Pane::Column(index));
                if super::alphabet::visible(state, index) {
                    panes.push(Pane::Alphabet(index));
                }
            }
        }
        if state.pane_track().is_some()
            || (super::radio_navigation::visible(state) && state.station_detail.is_some())
        {
            panes.push(Pane::Track);
        }
        if super::sonic_details::visible(state).is_some() {
            panes.push(Pane::Related);
        }
    }
    if workspace == View::Browse {
        for button in [LibraryButton::CloseTrack, LibraryButton::CloseRelated] {
            if button.area(&state.hit_regions).is_some() {
                panes.push(Pane::Button(button));
            }
        }
    }
    if !state.hit_regions.artist_links.is_empty() {
        panes.push(Pane::Artists);
    }
    if state.docked_queue.visible() {
        panes.push(Pane::Queue);
    }
    if !RailControl::visible(state).is_empty() {
        panes.push(Pane::Rail);
    }
    panes.push(Pane::Transport);
    if footer_items(state).next().is_some() {
        panes.push(Pane::Footer);
    }
    let current = if state.tui_rail_focus.is_some() {
        Pane::Rail
    } else if state.tui_footer_focus.is_some() {
        Pane::Footer
    } else if state.tui_transport_focus.is_some() {
        Pane::Transport
    } else if state.tui_artist_focus.is_some() {
        Pane::Artists
    } else if let Some(button) = state.tui_library_button {
        Pane::Button(button)
    } else if state.tui_description_submit_focused {
        Pane::DescriptionSubmit
    } else if state.tui_description_focused {
        Pane::Description
    } else if state.view == View::Queue {
        Pane::Queue
    } else if workspace == View::NowPlaying {
        if state.now_playing_focus == NowPlayingFocus::Artwork {
            Pane::Artwork
        } else {
            Pane::Visualizer
        }
    } else if state.alphabet_strip_focused {
        Pane::Alphabet(super::alphabet::focused_column(state))
    } else if super::sonic_details::focused(state) {
        Pane::Related
    } else if state.track_pane_focused {
        Pane::Track
    } else if state.category_column_focused {
        Pane::Sidebar
    } else if super::radio_navigation::visible(state) {
        Pane::Column(state.station_nav.focused_column)
    } else {
        Pane::Column(
            state
                .browse_nav()
                .map(|nav| nav.focused_column)
                .or_else(|| state.folder_state.as_ref().map(|nav| nav.focused_column))
                .unwrap_or(0),
        )
    };
    // Player metadata links belong to the player while its sheet is raised.
    let in_library = |pane: Pane| pane.library() && !(sheet && pane == Pane::Artists);
    if within_library {
        panes.retain(|p| in_library(*p));
    } else {
        // The Library gets one Tab stop in either traversal direction.
        let mut seen_library = false;
        panes.retain(|p| !in_library(*p) || !std::mem::replace(&mut seen_library, true));
    }
    if panes.is_empty() {
        return;
    }
    let index = panes
        .iter()
        .position(|p| *p == current || (!within_library && in_library(current) && in_library(*p)));
    let next = match index {
        Some(index) if backwards => (index + panes.len() - 1) % panes.len(),
        Some(index) => (index + 1) % panes.len(),
        None if backwards => panes.len() - 1,
        None => 0,
    };
    state.tui_sidebar_header = None;
    state.tui_cancel_download = None;
    state.tui_library_button = None;
    state.tui_player_link = None;
    state.tui_queue_type_focused = false;
    state.tui_transport_focus = None;
    state.tui_footer_focus = None;
    state.tui_rail_focus = None;
    state.tui_artist_focus = None;
    state.tui_column_header = None;
    state.tui_description_focused = false;
    state.tui_description_submit_focused = false;
    state.category_column_focused = false;
    state.alphabet_strip_focused = false;
    state.track_pane_focused = false;
    state.miller_scroll_manual = false;
    if let Some(child) = &mut state.sonic_details {
        child.details.focused = false;
    }
    if !matches!(panes[next], Pane::Queue) {
        state.set_view(workspace);
    }
    match panes[next] {
        Pane::Button(button) => state.tui_library_button = Some(button),
        Pane::Description => state.tui_description_focused = true,
        Pane::DescriptionSubmit => state.tui_description_submit_focused = true,
        Pane::Artists => {
            let mut links: Vec<_> = state
                .hit_regions
                .artist_links
                .iter()
                .filter(|link| link.generation == state.library_generation)
                .collect();
            links.sort_by_key(|link| (link.area.y, link.area.x));
            state.tui_artist_focus = if backwards {
                links.last()
            } else {
                links.first()
            }
            .map(|link| (*link).clone());
        }
        Pane::Sidebar => {
            if state.tui_player_raised() {
                state.set_view(View::Browse);
                state.tui_browsing_player = true;
            }
            state.category_column_focused = true;
        }
        Pane::Column(index) => {
            if sheet {
                state.set_view(View::Browse);
                state.tui_browsing_player = true;
            }
            if super::radio_navigation::visible(state) {
                state.station_nav.focused_column = index;
            } else if let Some(nav) = state.browse_nav_mut() {
                nav.focused_column = index;
                if let Some(column) = nav.focused_mut() {
                    column.header_selection = ColumnHeaderSelection::Items;
                }
            } else if let Some(nav) = &mut state.folder_state {
                nav.focused_column = index;
            }
            if !super::radio_navigation::visible(state)
                && state.tui_sidebar_group.is_none()
                && let Some(control) = super::column_controls::controls(state, index)
                    .first()
                    .copied()
            {
                super::column_controls::focus(state, index, control);
            }
        }
        Pane::Alphabet(index) => {
            if let Some(nav) = state.browse_nav_mut() {
                nav.focused_column = index;
            } else if let Some(folders) = &mut state.folder_state {
                folders.focused_column = index;
            }
            state.alphabet_strip_focused = true;
            state.alphabet_strip_index = 0;
        }
        Pane::Track => {
            state.track_pane_focused = true;
            state.track_pane_index = 0;
        }
        Pane::Related => {
            state.track_pane_focused = true;
            if let Some(child) = &mut state.sonic_details {
                child.details.focused = true;
            }
        }
        Pane::Artwork => {
            state.set_view(View::NowPlaying);
            state.now_playing_focus = NowPlayingFocus::Artwork;
            state.visualizer_tab_focused = false;
        }
        Pane::Visualizer => {
            state.set_view(View::NowPlaying);
            state.now_playing_focus = NowPlayingFocus::Tracks;
            state.visualizer_tab_focused = true;
        }
        Pane::Queue => {
            state.set_view(View::Queue);
            state.tui_queue_type_focused = !backwards;
            state.now_playing_focus = NowPlayingFocus::Tracks;
        }
        Pane::Rail => {
            let controls = RailControl::visible(state);
            state.tui_rail_focus = if backwards {
                controls.last()
            } else {
                controls.first()
            }
            .copied();
        }
        Pane::Transport => {
            let controls = super::transport_controls::visible(state);
            state.tui_transport_focus = if backwards {
                controls.last()
            } else {
                controls.first()
            }
            .copied();
        }
        Pane::Footer => {
            let index = if backwards {
                footer_items(state).last()
            } else {
                footer_items(state).next()
            };
            state.tui_footer_focus = index;
        }
    }
}

/// Controls in the always-visible queue shortcut rail.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RailControl {
    Next,
    History,
    Settings,
    Search,
    Commands,
    Radio,
    QueueType,
    QueueTools,
    Clear,
}

impl RailControl {
    #[cfg(feature = "terminal-ui")]
    pub fn visible(state: &AppState) -> Vec<Self> {
        use super::queue_controls::Menu;
        let regions = &state.hit_regions;
        let mut controls: Vec<_> = regions
            .queue_tabs
            .iter()
            .map(
                |(_, history)| {
                    if *history { Self::History } else { Self::Next }
                },
            )
            .collect();
        for (key, control) in [
            (KeyCode::Char(','), Self::Settings),
            (KeyCode::Char('f'), Self::Search),
            (KeyCode::Char(':'), Self::Commands),
        ] {
            if regions.footer_controls.iter().any(|(rect, index)| {
                !regions
                    .footer_area
                    .is_some_and(|area| area.intersects(*rect))
                    && FOOTER[*index].0 == key
            }) {
                controls.push(control);
            }
        }
        if regions.rail_radio.is_some()
            && state
                .station_nav
                .columns
                .first()
                .is_some_and(|column| !column.stations().is_empty())
        {
            controls.push(Self::Radio);
        }
        controls.extend(regions.queue_menus.iter().map(|(_, menu)| match menu {
            Menu::QueueType => Self::QueueType,
            Menu::Tools => Self::QueueTools,
        }));
        if regions.queue_clear.is_some() && super::queue_controls::can_clear_tab(state) {
            controls.push(Self::Clear);
        }
        controls
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Next => "Playing Next",
            Self::History => "Listening History",
            Self::Settings => "Settings",
            Self::Search => "Search",
            Self::Commands => "Commands",
            Self::Radio => "Radio Shortcut",
            Self::QueueType => "Queue Type",
            Self::QueueTools => "Queue Tools",
            Self::Clear => "Clear current queue tab",
        }
    }

    #[cfg(feature = "terminal-ui")]
    pub fn activate(self, state: &mut AppState) -> Vec<Action> {
        use super::{action::*, queue_controls::Menu};
        match self {
            Self::Next | Self::History => {
                let history = self == Self::History;
                if state.docked_queue.visible() && state.docked_queue.history() == history {
                    return vec![NavigationAction::ToggleQueuePanel.into()];
                }
                vec![QueueAction::ShowHistory(history).into()]
            }
            Self::Settings | Self::Search | Self::Commands => {
                state.tui_rail_focus = None;
                let index = FOOTER
                    .iter()
                    .position(|(_, _, label)| *label == self.label())
                    .unwrap();
                footer(state, index)
            }
            Self::Radio => {
                let preferred = crate::config::load_config()
                    .ok()
                    .and_then(|c| c.ui.library_radio_station);
                let stations = state
                    .station_nav
                    .columns
                    .first()
                    .map(|col| col.stations())
                    .unwrap_or_default();
                let command =
                    super::radio_navigation::shortcut_station(stations, preferred.as_deref())
                        .map(super::radio_navigation::shortcut_command);
                command
                    .map(|command| super::command_palette::run(command, state))
                    .unwrap_or_default()
            }
            Self::QueueType => Menu::QueueType.open(state),
            Self::QueueTools => Menu::Tools.open(state),
            Self::Clear => super::transport_controls::activate(
                state,
                super::transport_controls::TransportControl::Clear,
            ),
        }
    }
}

/// Footer controls in visual order; their commands use the same keyboard reducer.
#[cfg(feature = "terminal-ui")]
pub const FOOTER: &[(KeyCode, &str, &str)] = &[
    #[cfg(not(target_os = "macos"))]
    (KeyCode::Char('['), " [ ", "Show / Hide Sidebar"),
    (KeyCode::Left, " ← ", "Back"),
    (KeyCode::Char(','), " ⚙ ", "Settings"),
    (KeyCode::Char('f'), " / ", "Search"),
    (KeyCode::Char(':'), " : ", "Commands"),
    #[cfg(not(target_os = "macos"))]
    (KeyCode::Char(']'), " ] ", "Show / Hide Queue"),
];

#[cfg(feature = "terminal-ui")]
pub(crate) const DOWNLOAD_STATUS: usize = FOOTER.len();

#[cfg(feature = "terminal-ui")]
pub(crate) fn footer_items(state: &AppState) -> impl DoubleEndedIterator<Item = usize> + '_ {
    state
        .hit_regions
        .footer_controls
        .iter()
        .filter_map(|(rect, index)| {
            state
                .hit_regions
                .footer_area
                .filter(|area| area.intersects(*rect))
                .map(|_| *index)
        })
        .chain(state.hit_regions.download_status.map(|_| DOWNLOAD_STATUS))
}

/// Activate a footer control through the normal input path.
#[cfg(feature = "terminal-ui")]
pub fn footer(state: &mut AppState, index: usize) -> Vec<Action> {
    state.tui_footer_focus = None;
    if index == DOWNLOAD_STATUS {
        return state
            .current_notification()
            .and_then(|n| n.target)
            .map(|target| match target {
                NotificationTarget::Downloads => super::downloads::Command::Open.into(),
                NotificationTarget::RefreshLibrary => {
                    super::action::SystemAction::RefreshCategory(RefreshCategory::Artists).into()
                }
            })
            .into_iter()
            .collect();
    }
    match FOOTER.get(index).map(|entry| entry.0) {
        Some(KeyCode::Char('[')) => vec![super::action::NavigationAction::ToggleSidebar.into()],
        Some(KeyCode::Left) => vec![super::action::NavigationAction::Back.into()],
        Some(KeyCode::Char(',')) => vec![if state.view == View::Settings {
            super::action::NavigationAction::SetView(View::Browse).into()
        } else {
            super::action::SettingsAction::OpenSettings.into()
        }],
        Some(KeyCode::Char('f')) => vec![super::action::SearchAction::OpenSearchPopup.into()],
        Some(KeyCode::Char(':')) => {
            state.palette.player_context = false;
            super::command_palette::open(state)
        }
        Some(KeyCode::Char(']')) => vec![super::action::NavigationAction::ToggleQueuePanel.into()],
        _ => vec![],
    }
}

/// Context for the selected terminal control, without tooltip overlays.
#[cfg(feature = "terminal-ui")]
pub fn status(state: &AppState) -> Option<String> {
    if state.view == View::Browse
        && let Some(button) = state.tui_sidebar_header
    {
        return Some(
            match button {
                SidebarButton::Toggle if state.tui_sidebar_visible => "Hide Library",
                SidebarButton::Toggle => "Show Library",
                SidebarButton::Back => "Back",
            }
            .into(),
        );
    }
    if state.tui_cancel_download.is_some() {
        return Some("Cancel Download".into());
    }
    if let Some(button) = state.tui_library_button {
        return Some(
            match button {
                LibraryButton::CloseTrack | LibraryButton::CloseRelated => "Close Track Details",
            }
            .into(),
        );
    }
    if let Some(control) = state.tui_rail_focus {
        return Some(control.label().into());
    }
    if state.tui_queue_type_focused {
        return Some(format!("Queue Type: {}", super::queue_modes::label(state)));
    }
    if state.tui_description_submit_focused && describing(state) {
        return Some("Search".into());
    }
    if let Some(index) = state.tui_footer_focus {
        return FOOTER.get(index).map(|(_, _, label)| (*label).to_owned());
    }
    if let Some(control) = state.tui_transport_focus {
        return Some(control.label().to_owned());
    }
    if let Some(link) = &state.tui_artist_focus {
        return Some(format!("{} · Artist Details", link.name));
    }
    if let Some(focus) = state.tui_column_header {
        use super::column_controls::ColumnControl::*;
        return Some(
            match focus.control {
                ArtistBio => "Artist Biography",
                Details => "Album Info",
                FavoriteAlbum => "Toggle Album Favorite",
                RemoveAlbumDownload => "Remove Download",
                DownloadAlbum => "Download Album",
                PlaylistEdit => "Edit Playlist / Done",
                SavePlaylist => "Save as playlist",
                Filter => "Filter Column",
                Play => "Play",
                Next => "Play Next",
                Add => "Add to Queue",
                Options => "View Options",
                Close => "Close Column",
                ArtistMix => "Artist Mix",
            }
            .into(),
        );
    }
    if state.view == View::NowPlaying && state.visualizer_tab_focused {
        return Some(state.visualizer_tab.name().into());
    }
    if state.view == View::Queue && state.now_playing_focus == NowPlayingFocus::Tools {
        return Some(super::queue_controls::Menu::Tools.label().into());
    }
    if state.track_pane_focused {
        let index = super::sonic_details::visible(state)
            .filter(|child| child.details.focused)
            .map_or(state.track_pane_index, |child| child.details.action_index);
        return super::column_controls::DetailControl::ALL
            .get(index)
            .map(|control| {
                use crate::app::playback_controls::TrackRange;
                control
                    .label_for(if state.tui_shift_held {
                        TrackRange::Following
                    } else {
                        TrackRange::Single
                    })
                    .to_owned()
            });
    }
    if state.view == View::Browse
        && let Some(id) = state
            .browse_nav()
            .and_then(|nav| nav.focused())
            .and_then(|col| col.selected_item())
            .and_then(|item| item.pending_download())
    {
        return super::downloads::pending_status(state, id)
            .map(|status| format!("{status} · x / Delete: Cancel download"));
    }
    None
}

/// A retained column filter captures typing only while its own column has focus.
#[cfg(feature = "terminal-ui")]
pub fn filter_focused(state: &AppState) -> bool {
    matches!(state.popups.modal(), super::state::Modal::Closed)
        && !state.palette.open
        && state.list_filter.active
        && state.list_filter.category == state.browse_category
        && state.view == View::Browse
        && !state.category_column_focused
        && !state.track_pane_focused
        && !state.alphabet_strip_focused
        && state.tui_transport_focus.is_none()
        && state.tui_footer_focus.is_none()
        && state.tui_rail_focus.is_none()
        && state.tui_artist_focus.is_none()
        && !state.tui_description_focused
        && !state.tui_description_submit_focused
        && state
            .tui_column_header
            .is_none_or(|focus| focus.control == super::column_controls::ColumnControl::Filter)
        && state
            .browse_nav()
            .map(|nav| nav.focused_column)
            .or_else(|| state.folder_state.as_ref().map(|nav| nav.focused_column))
            == Some(state.list_filter.column)
}
