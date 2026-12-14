use ratatui::layout::Rect;

/// Registry of all clickable regions, populated each frame during render.
#[derive(Debug, Default, Clone)]
pub struct HitRegions {
    /// Visible overflowing titles retain their clock between terminal frames.
    pub header_clocks: Vec<(usize, String, usize, std::time::Instant)>,
    pub download_cancel: Vec<(Rect, String)>,
    pub download_status: Option<Rect>,
    /// Visible grapheme boundaries of the focused single-line editor.
    pub text_input: Option<TextInputRegion>,
    /// First visible display item of each rendered column.
    pub miller_offsets: Vec<(usize, usize)>,
    /// Artwork viewport offsets and extent in terminal lines.
    pub grid_scroll: Vec<(usize, AlbumScroll)>,
    /// Visible artwork item bounds with their column and original item index.
    pub miller_item_rows: Vec<(usize, Rect, usize)>,
    /// Visible album grids, with their column index, tile count per row, and viewport.
    pub album_grids: Vec<(usize, usize, Rect)>,
    pub artist_links: Vec<ArtistLink>,
    pub detail_links: Vec<DetailLink>,
    pub recommendation_pages: Vec<(Rect, usize, usize, usize)>,
    pub album_related: Vec<(
        Rect,
        crate::library::models::Track,
        crate::app::library_details::Destination,
    )>,
    /// Full ribbon length and leftmost visible slot from the last frame.
    pub miller_viewport: Option<(usize, usize)>,
    /// Close affordance for the topmost terminal overlay.
    pub popup_close: Option<Rect>,
    pub popup_outer: Option<Rect>,
    pub motion_hidden: Vec<Rect>,
    pub player_overlay: Option<Rect>,
    pub transport_artwork: Option<Rect>,
    pub player_artwork: Option<Rect>,
    pub player_reader: Option<Rect>,
    pub player_toggle: Option<Rect>,
    pub description_input: Option<Rect>,
    pub sidebar_group: Option<(Rect, usize)>,
    pub fullscreen_modes: Vec<(Rect, usize)>,
    pub fullscreen_exit: Option<Rect>,
    pub settings_sections: Vec<(Rect, crate::app::state::SettingsSection)>,
    pub settings_pages: Vec<(Rect, crate::app::state::SettingsPage)>,
    pub settings_preview: Option<Rect>,
    pub settings_apply: Option<Rect>,
    pub settings_reset_view: Option<Rect>,
    pub settings_back: Option<Rect>,
    pub settings_categories: Option<Rect>,
    pub settings_about: Option<ScrollableTextRegion>,
    pub library_option_pages: Vec<(Rect, crate::app::sources::options::OptionsPage)>,
    pub library_option_scroll: usize,
    pub biography_google: Option<Rect>,
    pub biography_text: Option<ScrollableTextRegion>,
    pub settings_presa: Option<SettingsContentRegion>,
    /// Actual wrapped help content and viewport.
    pub help: Option<ScrollableTextRegion>,
    // ── Modal popups (checked first, highest priority) ──────────────────────
    /// Confirm dialog (Yes/No buttons).
    pub confirm_dialog: Option<DialogRegions>,
    /// Ordered form controls / account action buttons.
    pub library_dialog: Vec<Rect>,

    /// Library picker (F3 popup).
    pub library_picker: Option<PopupListRegions>,
    pub library_manager_rows: Option<SettingsContentRegion>,
    pub library_manager_actions: Vec<(Rect, crate::app::Action)>,

    /// Search/filter popup (Ctrl+F overlay).
    pub search_popup: Option<SearchPopupRegions>,

    /// Command palette overlay (`:` palette).
    pub command_palette: Option<CommandPaletteRegions>,

    /// Sort popup (Ctrl+S).
    pub sort_popup: Option<SortPopupRegions>,

    /// Artist radio picker popup.
    pub artist_radio_picker: Option<PopupListRegions>,
    pub artist_radio_start: Option<Rect>,

    /// Adventure launcher popup.
    pub adventure_launcher: Option<AdventureLauncherRegions>,

    // ── Chrome (always present when not in Auth view) ───────────────────────
    /// Tab bar (top row).
    pub tab_bar: Option<TabBarRegions>,

    /// Transport bar (playback controls, seek bar).
    pub transport: Option<TransportRegions>,

    pub footer_area: Option<Rect>,
    /// Navigation buttons shared by the fixed footer and shortcut rail.
    pub footer_controls: Vec<(Rect, usize)>,
    pub description_submit: Option<Rect>,

    // ── Content (view-dependent, mutually exclusive) ────────────────────────
    /// Category selector column (Browse view, column 0).
    pub category_column: Option<CategoryColumnRegion>,
    /// Noninteractive Search landing panel, replacing the retained browse columns.
    pub search_landing: Option<Rect>,

    /// Browse alphabet jump strip (between category column and the
    /// first Miller column when on Library + sortable).
    pub alphabet_strip: Option<AlphabetStripRegions>,

    /// Miller columns (Browse view, content columns).
    pub miller_columns: Option<MillerRegions>,
    pub player_sync_column: Option<Rect>,
    pub player_sync_rows: Vec<(Rect, usize, crate::app::player_sync::Command)>,
    pub station_rows: Vec<(Rect, usize, String)>,
    pub station_play: Option<(Rect, String)>,
    pub history_rows: Vec<(Rect, usize)>,
    pub sidebar_toggle: Option<Rect>,
    pub sidebar_back: Option<Rect>,
    pub sheet_library_area: Option<Rect>,
    pub queue_clear: Option<Rect>,
    pub rail_radio: Option<Rect>,
    pub queue_tabs: Vec<(Rect, bool)>,
    pub queue_menus: Vec<(Rect, crate::app::queue_controls::Menu)>,

    /// Track-details pane regions (right-side pane on Browse view
    /// when a Track row is focused). Holds the Play button rect
    /// and the per-similar-track row rects so the mouse handler
    /// can dispatch the right action.
    pub track_pane: Option<TrackPaneRegions>,
    pub sonic_details: Option<TrackPaneRegions>,

    /// Queue view content areas.
    pub queue_content: Option<QueueRegions>,

    /// Now Playing visualizer content areas.
    pub now_playing_content: Option<NowPlayingRegions>,
    pub graphical_visualizer: Option<Rect>,

    /// Similar popup (outer rect).
    pub similar_content: Option<SimilarRegions>,

    /// Related popup (outer rect).
    pub related_content: Option<RelatedRegions>,

    /// Niri-style horizontal scrollbar at the bottom of the Browse
    /// view in scrolling Miller-column mode. Populated when there
    /// are more ribbon slots than fit on screen; the mouse handler
    /// translates click / drag positions into a manual ribbon
    /// scroll position.
    pub miller_h_scrollbar: Option<MillerHScrollbar>,
}

/// Cell geometry for native input-method placement and pointer selection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextInputRegion {
    pub target: crate::app::terminal_text::Target,
    pub area: Rect,
    /// UTF-16 document offset and terminal column, including the final caret.
    pub carets: Vec<(usize, u16)>,
}
impl TextInputRegion {
    /// Clamp a document position to the nearest visible grapheme boundary.
    pub fn column(&self, offset: usize) -> u16 {
        self.carets
            .iter()
            .min_by_key(|(index, _)| index.abs_diff(offset))
            .map_or(self.area.x, |(_, column)| *column)
    }
    /// Resolve a pointer column to the nearest visible document boundary.
    pub fn offset(&self, column: u16) -> usize {
        self.carets
            .iter()
            .min_by_key(|(_, x)| x.abs_diff(column))
            .map_or(0, |(index, _)| *index)
    }
}

/// A library destination bound to the source generation that rendered its label.
#[derive(Debug, Clone)]
pub struct ArtistLink {
    pub area: Rect,
    pub generation: u64,
    pub key: String,
    pub name: String,
}

impl ArtistLink {
    /// Resolve a visible name through the shared library-details navigation path.
    pub fn action(&self, generation: u64) -> Option<crate::app::Action> {
        (self.generation == generation).then(|| {
            crate::app::action::BrowseAction::OpenDetailsInLibrary {
                track: Box::new(crate::library::models::Track {
                    grandparent_rating_key: Some(self.key.clone()),
                    grandparent_title: Some(self.name.clone()),
                    ..Default::default()
                }),
                destination: crate::app::library_details::Destination::Artist,
            }
            .into()
        })
    }
}

/// A rendered track or album name retaining its library and destination identity.
#[derive(Debug, Clone)]
pub struct DetailLink {
    pub area: Rect,
    pub generation: u64,
    pub track_key: String,
    pub playback_id: u64,
    pub destination: crate::app::library_details::Destination,
}
impl DetailLink {
    /// Ignore stale render feedback after a library change.
    pub fn action(&self, state: &crate::app::AppState) -> Option<crate::app::Action> {
        (self.generation == state.library_generation
            && self.playback_id == state.playback.request_id)
            .then_some(())?;
        state
            .current_track()
            .filter(|track| track.rating_key == self.track_key)
            .map(|track| {
                crate::app::action::BrowseAction::OpenDetailsInLibrary {
                    track: Box::new(track.clone()),
                    destination: self.destination,
                }
                .into()
            })
    }
}

/// Visible selectable rows in settings; headings and spacers have no hit target.
#[derive(Debug, Clone)]
pub struct SettingsContentRegion {
    pub inner: Rect,
    pub rows: Vec<(Rect, usize)>,
    pub scroll_offset: usize,
    pub total_lines: usize,
}

impl HitRegions {
    pub fn album_grid_columns(&self, column: usize) -> usize {
        self.album_grids
            .iter()
            .find(|(index, _, _)| *index == column)
            .map_or(1, |(_, columns, _)| *columns)
    }

    /// Reset all regions. Called at the start of each render frame.
    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

// ── Sub-structs ─────────────────────────────────────────────────────────────

#[derive(Debug, Clone)]
pub struct ScrollableTextRegion {
    pub area: Rect,
    pub lines: usize,
    pub visible: usize,
}
impl ScrollableTextRegion {
    pub fn max_scroll(&self) -> u16 {
        self.lines
            .saturating_sub(self.visible)
            .min(u16::MAX as usize) as u16
    }
}

/// Horizontal scrollbar for the scrolling Miller-column ribbon.
/// `rail` is the full clickable strip (one row tall, full content
/// width). The thumb visually highlights the segment
/// `[thumb_x, thumb_x + thumb_w)` inside the rail.
#[derive(Debug, Clone)]
pub struct MillerHScrollbar {
    pub rail: Rect,
    pub thumb_x: u16,
    pub thumb_w: u16,
    /// Total ribbon slots — used to map a click x-position into a
    /// ribbon scroll offset (`(rel_x * total) / rail.width`).
    pub total: usize,
    pub visible: usize,
}

/// Confirm dialog regions (Yes/No buttons).
#[derive(Debug, Clone)]
pub struct DialogRegions {
    pub outer: Rect,
    pub yes_button: Rect,
    pub no_button: Rect,
}

/// A simple popup with a list of items.
#[derive(Debug, Clone)]
pub struct PopupListRegions {
    /// Outer popup rect (border included).
    pub outer: Rect,
    /// Inner area where items are rendered.
    pub items_area: Rect,
    /// Number of items in the list.
    pub item_count: usize,
}

/// Search/filter popup regions.
#[derive(Debug, Clone)]
pub struct SearchPopupRegions {
    /// Outer popup rect.
    pub outer: Rect,
    pub hits: Vec<crate::app::library_details::SearchHit>,
    /// Search input area (3 rows with border).
    pub input_area: Rect,
    /// Results list area.
    pub results_area: Rect,
}

/// Command palette overlay regions. Clicking inside `outer` but not
/// on a `rows` rect is a no-op (keeps the palette open). Clicking
/// outside `outer` cancels (closes) the palette. Clicking a row
/// selects that row and executes its command.
#[derive(Debug, Clone)]
pub struct CommandPaletteRegions {
    /// Outer popup rect (border included).
    pub outer: Rect,
    /// One rect per visible row, paired with the index into
    /// `state.palette.matches` (NOT `state.palette.entries` —
    /// `matches` is the filtered slice the renderer iterates over).
    pub rows: Vec<(Rect, usize)>,
}

/// Sort popup regions.
#[derive(Debug, Clone)]
pub struct SortPopupRegions {
    /// Outer popup rect (border included).
    pub outer: Rect,
    pub controls: Vec<(Rect, usize)>,
    pub artwork_slider: Option<Rect>,
}

/// Single Journey form controls and visible endpoint/preview rows.
#[derive(Debug, Clone)]
pub struct AdventureLauncherRegions {
    pub outer: Rect,
    pub results: Rect,
    pub controls: Vec<(Rect, crate::app::journey::JourneyControl)>,
    pub tabs: Vec<(Rect, crate::app::state::SearchTab)>,
    pub rows: Vec<(Rect, usize)>,
}

/// Tab bar regions.
#[derive(Debug, Clone)]
pub struct TabBarRegions {
    /// Library name label (clickable to open library picker).
    pub library_label: Option<Rect>,
    /// Quit button.
    pub quit_button: Option<Rect>,
    /// Navigation tabs: (rect, tab_index).
    pub tabs: Vec<(Rect, usize)>,
}

/// Transport bar regions.
#[derive(Debug, Clone)]
pub struct TransportRegions {
    pub area: Rect,
    pub controls: Vec<(Rect, crate::app::transport_controls::TransportControl)>,
    /// Play/pause button area.
    pub play_pause: Rect,
    /// Seek bar area.
    pub seekbar: Rect,
    /// Previous track button.
    pub prev_track: Rect,
    /// Next track button.
    pub next_track: Rect,
    /// Track info area (clickable to go to Now Playing).
    pub track_info: Option<Rect>,
    /// Search/filter icon area (left of speaker icon).
    pub search_icon: Option<Rect>,
    /// Speaker icon area (clickable to show volume slider).
    pub speaker_icon: Option<Rect>,
    /// Volume slider bar area (when visible).
    pub volume_slider: Option<Rect>,
}

/// Browse alphabet jump strip — one rect per visible letter, in
/// displayed section order.
#[derive(Clone, Debug)]
pub struct AlphabetStripRegions {
    pub area: Rect,
    /// Hit rectangle and index in the displayed column's alphabet sections.
    pub letters: Vec<(Rect, usize)>,
}

/// The three playback controls and visible similar tracks in a detail pane.
#[derive(Debug, Clone)]
pub struct TrackPaneRegions {
    pub scroll: u16,
    pub max_scroll: u16,
    pub outer: Rect,
    pub play_button: Rect,
    pub add_button: Rect,
    pub next_button: Rect,
    /// (rect, index-into-similar-list) per visible similar track.
    pub similar_rows: Vec<(Rect, usize)>,
    /// Hit rect for the small "x" close glyph in the top-right
    /// corner. The pane is treated as a standard rightmost column
    /// for closing purposes — clicking the glyph clears the pane.
    pub close_x: Option<Rect>,
}

/// Category selector column region (Browse view, column 0).
#[derive(Debug, Clone)]
pub struct CategoryColumnRegion {
    pub scroll_offset: usize,
    /// Outer area (including border).
    pub area: Rect,
    /// Inner area (border excluded).
    pub inner: Rect,
    /// Number of category items.
    pub item_count: usize,
}

#[derive(Debug, Clone, Copy)]
pub struct AlbumScroll {
    pub first: usize,
    pub bands: usize,
    pub max_first: usize,
}

/// A single Miller column's registered geometry.
#[derive(Debug, Clone)]
pub struct MillerColumnRegion {
    /// Scrollbar units for a column containing tracks and recommendation bands.
    pub album_scroll: Option<AlbumScroll>,
    /// Wrapped album metadata scroll limit, absent for item columns.
    pub details_max_scroll: Option<usize>,
    /// Which column index in the navigation this represents.
    pub col_idx: usize,
    /// Outer area (including border).
    pub area: Rect,
    /// Inner area (border excluded).
    pub inner: Rect,
    /// Rows per item (1 or 2). Meaningless when `is_art_mode` is true.
    pub rows_per_item: u16,
    /// Whether this column is in artwork grid mode.
    pub is_art_mode: bool,
    /// Hit rect for the small "x" close glyph in the top-right
    /// corner. `None` for the root column (which isn't closeable).
    /// A click anywhere in this rect closes this column and every
    /// column to its right.
    pub close_x: Option<Rect>,
    /// Artist Mix icon next to the column close control.
    /// Opens this column’s existing sort/artwork/grouping options.
    pub view_options: Option<Rect>,
    /// Terminal header controls, including the title/filter field.
    pub controls: Vec<(Rect, crate::app::column_controls::ColumnControl)>,
}

/// Miller columns layout regions.
#[derive(Debug, Clone)]
pub struct MillerRegions {
    /// Full area encompassing all columns.
    pub area: Rect,
    /// Per-column geometry.
    pub columns: Vec<MillerColumnRegion>,
}

/// Queue view regions.
#[derive(Debug, Clone)]
pub struct QueueRegions {
    /// Track list area (middle column).
    pub track_list: Rect,
    /// Track list inner area (border excluded).
    pub track_list_inner: Rect,
    /// Artwork area (right column).
    pub art_area: Rect,
}

/// Now Playing visualizer regions.
#[derive(Debug, Clone)]
pub struct NowPlayingRegions {
    /// Visualizer panel tab bar area (1 row for waveform/spectrum/spectrogram tabs).
    pub visualizer_tab_area: Rect,
    /// Visualizer panel content area (seekable waveform/spectrum/spectrogram area).
    pub visualizer_content_area: Rect,
}

/// Similar popup regions.
#[derive(Debug, Clone)]
pub struct SimilarRegions {
    /// Footer retry action, without a keyboard focus stop.
    pub retry_hint: Option<Rect>,
    /// Border enclosing the results list, separate from the whole popup.
    pub list_outer: Rect,
    /// Outer popup rect.
    pub outer: Rect,
    /// Inner content area (border excluded).
    pub inner: Rect,
    /// Rows per item (always 2 for similar view).
    pub rows_per_item: u16,
    /// Footer [Tab] hint clickable area.
    pub tab_hint: Option<Rect>,
}

/// Related popup regions.
#[derive(Debug, Clone)]
pub struct RelatedRegions {
    /// Outer popup rect.
    pub outer: Rect,
    /// Inner content area (border excluded).
    pub inner: Rect,
}

pub struct RenderFeedback {
    pub hit_regions: HitRegions,
    pub marquee: crate::app::state::MarqueeState,
    pub marquee_subtitle: crate::app::state::MarqueeState,
}

impl crate::app::AppState {
    pub fn apply_render_feedback(&mut self, feedback: RenderFeedback) {
        if let Some((count, start)) = feedback.hit_regions.miller_viewport
            && (self.miller_reveal_right
                || self
                    .hit_regions
                    .miller_viewport
                    .is_some_and(|(previous, _)| count > previous))
        {
            self.miller_scroll_col = start;
            self.miller_scroll_manual = true;
        }
        self.miller_reveal_right = false;
        self.hit_regions = feedback.hit_regions;
        self.marquee = feedback.marquee;
        self.marquee_subtitle = feedback.marquee_subtitle;
    }
}
