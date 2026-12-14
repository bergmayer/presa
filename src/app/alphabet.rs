//! Alphabet destinations in the order of the displayed items, independent of grid geometry.
use super::state::{AppState, BrowseCategory, BrowseItem};

pub const THRESHOLD: usize = 128;

#[cfg(all(test, feature = "mobile"))]
thread_local! { pub(crate) static INDEX_VISITS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) }; }

#[derive(Debug, PartialEq, Eq)]
pub struct Section<'a> {
    pub letter: char,
    pub position: usize,
    pub index: usize,
    pub key: &'a str,
}

pub fn bucket(title: &str, offset: usize) -> char {
    match super::handlers::helpers::sort_letter(title, offset).unwrap_or('%') {
        c if c.is_ascii_alphabetic() => c.to_ascii_uppercase(),
        c if c.is_ascii_digit() => '0',
        c if c.is_ascii() => '%',
        _ => '文',
    }
}

pub fn focused_column(state: &AppState) -> usize {
    if state.browse_category == BrowseCategory::Folders {
        state
            .folder_state
            .as_ref()
            .map_or(0, |nav| nav.focused_column)
    } else {
        state.browse_nav().map_or(0, |nav| nav.focused_column)
    }
}

/// Eligible rows with their display position and original row identity.
fn displayed(state: &AppState, column: usize) -> impl Iterator<Item = (usize, usize, &str, &str)> {
    let catalog = state.browse_nav().and_then(|nav| nav.columns.get(column));
    let folders = (state.browse_category == BrowseCategory::Folders)
        .then(|| state.folder_state.as_ref()?.columns.get(column))
        .flatten();
    let total = catalog.map_or_else(|| folders.map_or(0, |c| c.items.len()), |c| c.items.len());
    let rows = super::filtering::DisplayedRows::new(state, column, total);
    (0..rows.count).filter_map(move |position| {
        #[cfg(all(test, feature = "mobile"))]
        INDEX_VISITS.with(|visits| visits.set(visits.get() + 1));
        let index = rows.source_index(position);
        if let Some(folders) = folders {
            let row = folders.items.get(index)?;
            return Some((position, index, row.key.as_str(), row.title.as_str()));
        }
        let row = catalog?.items.get(index)?;
        Some((position, index, row.key(), item_title(row)?))
    })
}

pub(super) fn item_title(row: &BrowseItem) -> Option<&str> {
    match row {
        BrowseItem::AllArtists
        | BrowseItem::AllTracks { .. }
        | BrowseItem::ArtistInfo { .. }
        | BrowseItem::Compilations
        | BrowseItem::Appearances { .. }
        | BrowseItem::CompilationTracks { .. } => None,
        _ => Some(row.title()),
    }
}

pub fn visible(state: &AppState, column: usize) -> bool {
    !sections(state, column).is_empty()
}

/// Keep the first visible destination for each letter.
fn compute_sections(state: &AppState, column: usize) -> Vec<Section<'_>> {
    if displayed(state, column).nth(THRESHOLD - 1).is_none() {
        return vec![];
    }
    // Artist columns in their default order and explicit title sorts already
    // declare their ordering. Display buckets are coarser than the sort key.
    let ordered_by_name = state
        .browse_nav()
        .and_then(|nav| nav.columns.get(column))
        .is_some_and(|col| {
            col.sort_mode == super::state::ColumnSortMode::ByTitle
                || state.column_options_type(column) == Some(super::state::SortColumnType::Artist)
        });
    let mut sections = vec![];
    let mut seen = [false; 29];
    let mut last_letter: Option<char> = None;
    let mut direction = None;
    for (position, index, key, title) in displayed(state, column) {
        let letter = bucket(title, 0);
        let slot = match letter {
            '%' => 0,
            '0' => 1,
            'A'..='Z' => 2 + (letter as usize - 'A' as usize),
            _ => 28,
        };
        if sections
            .last()
            .is_some_and(|last: &Section| last.letter == letter)
        {
            continue;
        }
        // Punctuation can sort on either side of digits. Keep its first destination.
        if std::mem::replace(&mut seen[slot], true) {
            if ordered_by_name || !letter.is_ascii_alphabetic() {
                continue;
            }
            return vec![];
        }
        if !ordered_by_name && letter.is_ascii_alphabetic() {
            if let Some(previous) = last_letter {
                let order = letter.cmp(&previous);
                if direction.replace(order).is_some_and(|prior| prior != order) {
                    return vec![];
                }
            }
            last_letter = Some(letter);
        }

        sections.push(Section {
            letter,
            position,
            index,
            key,
        });
    }
    sections
}

/// Reuse destinations until the column ordering or displayed filter changes.
pub fn sections(state: &AppState, column: usize) -> Vec<Section<'_>> {
    let filter = &state.list_filter;
    let revision = filter
        .results
        .as_ref()
        .filter(|_| {
            filter.active && filter.category == state.browse_category && filter.column == column
        })
        .map(|result| (filter.version, result.matched_indices.len()));
    let catalog = state.browse_nav().and_then(|nav| nav.columns.get(column));
    let folder = (state.browse_category == BrowseCategory::Folders)
        .then(|| state.folder_state.as_ref()?.columns.get(column))
        .flatten();
    if let Some(col) = catalog {
        use super::state::{ColumnSortMode, PlayAllRow};
        match col.sort_mode {
            ColumnSortMode::ByTitle => {}
            ColumnSortMode::Default
                if !matches!(
                    col.play_all_row,
                    Some(PlayAllRow::Album { .. } | PlayAllRow::Playlist { .. })
                ) && !(column == 0 && state.sources.nav_collection.is_some())
                    && col.playlist_positions.is_empty() => {}
            _ => return vec![],
        }
    }
    let Some((cache, row_count)) = folder
        .map(|c| (&c.alphabet, c.items.len()))
        .or_else(|| catalog.map(|c| (&c.alphabet, c.items.len())))
    else {
        return vec![];
    };
    let mut cached = cache
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if cached
        .as_ref()
        .is_none_or(|c| c.filter != revision || c.row_count != row_count)
    {
        *cached = Some(crate::library::folder::AlphabetCache {
            filter: revision,
            row_count,
            destinations: compute_sections(state, column)
                .into_iter()
                .map(|s| (s.letter, s.position, s.index))
                .collect(),
        });
    }
    cached
        .as_ref()
        .unwrap()
        .destinations
        .iter()
        .filter_map(|&(letter, position, index)| {
            let key = if let Some(col) = folder {
                col.items.get(index)?.key.as_str()
            } else {
                catalog?.items.get(index)?.key()
            };
            Some(Section {
                letter,
                index,
                position,
                key,
            })
        })
        .collect()
}

pub fn letter_position(
    state: &AppState,
    column: usize,
    letter: char,
    second: bool,
) -> Option<usize> {
    let first = if second {
        let title = if state.browse_category == BrowseCategory::Folders {
            let col = state.folder_state.as_ref()?.columns.get(column)?;
            col.items.get(col.selected_index)?.title.as_str()
        } else {
            item_title(state.browse_nav()?.columns.get(column)?.selected_item()?)?
        };
        Some(bucket(title, 0))
    } else {
        None
    };
    let letter = if letter == '#' {
        '0'
    } else {
        letter.to_ascii_uppercase()
    };
    if !second
        && let Some(section) = sections(state, column)
            .into_iter()
            .find(|s| s.letter == letter)
    {
        return Some(section.position);
    }
    displayed(state, column)
        .find(|(_, _, _, title)| {
            first.is_none_or(|first| bucket(title, 0) == first)
                && bucket(title, usize::from(second)) == letter
        })
        .map(|(position, _, _, _)| position)
}

/// Highlight the displayed destination without activating it.
pub fn jump(state: &mut AppState, column: usize, letter: char, second: bool) -> bool {
    let Some(position) = letter_position(state, column, letter, second) else {
        return false;
    };
    let count = if state.browse_category == BrowseCategory::Folders {
        state.folder_state.as_ref().unwrap().columns[column]
            .items
            .len()
    } else {
        state.browse_nav().unwrap().columns[column].items.len()
    };
    let displayed = super::filtering::DisplayedRows::new(state, column, count);
    let index = displayed.source_index(position);
    if displayed.filtering {
        state.list_filter.selected = position;
    }
    if state.browse_category == BrowseCategory::Folders {
        state.folder_state.as_mut().unwrap().columns[column].selected_index = index;
    } else {
        let col = &mut state.browse_nav_mut().unwrap().columns[column];
        col.selected_index = index;
        col.header_selection = super::state::ColumnHeaderSelection::Items;
    }
    state.scroll.browse = Some((column, position));
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::state::{BrowseColumn, ListFilterResults};

    #[cfg(feature = "mobile")]
    #[test]
    fn repeated_rail_redraws_do_not_visit_the_catalog() {
        let mut state = AppState::new();
        let rows = (0..50_000)
            .map(|i| BrowseItem::Artist {
                title: format!("Artist {i}"),
                key: i.to_string(),
                thumb: None,
                is_placeholder: false,
            })
            .collect();
        state
            .artist_nav
            .columns
            .push(BrowseColumn::new("Artists", rows));
        for filtered in [false, true] {
            state.list_filter.active = filtered;
            if filtered {
                state.list_filter.results = Some(ListFilterResults {
                    matched_indices: (0..50_000).step_by(3).collect(),
                    ..Default::default()
                });
            }
            assert!(visible(&state, 0));
            let visits = INDEX_VISITS.with(|n| n.get());
            for _ in 0..100 {
                assert!(visible(&state, 0));
            }
            assert_eq!(INDEX_VISITS.with(|n| n.get()), visits);
        }
    }

    #[test]
    fn alphabet_targets_keep_identity_and_display_order_after_filtering() {
        let mut state = AppState::new();
        let mut rows = vec![BrowseItem::AllArtists];
        rows.extend((1..=128).map(|index| {
            BrowseItem::Artist {
                key: index.to_string(),
                title: match index {
                    128 => "東京",
                    127 => "!first",
                    126 => "7 songs",
                    125 => "The Air",
                    _ => "Echo",
                }
                .into(),
                thumb: None,
                is_placeholder: false,
            }
        }));
        state
            .artist_nav
            .columns
            .push(BrowseColumn::new("Artists", rows));
        state.list_filter.active = true;
        state.list_filter.results = Some(ListFilterResults {
            matched_indices: (0..=128).rev().collect(),
            ..Default::default()
        });
        let targets = sections(&state, 0);
        assert_eq!(
            targets.iter().map(|s| s.letter).collect::<String>(),
            "文%0AE"
        );
        assert_eq!(
            (targets[4].key, targets[4].index, targets[4].position),
            ("124", 124, 4)
        );
        state
            .list_filter
            .results
            .as_mut()
            .unwrap()
            .matched_indices
            .remove(0);
        assert!(sections(&state, 0).is_empty());
    }

    #[test]
    fn sorted_artist_names_keep_the_rail_when_punctuation_straddles_digits() {
        let mut state = AppState::new();
        let mut names = vec![
            "!artist",
            "10cc",
            ":Of the Wand & the Moon:",
            "Air",
            "The Beach Boys",
        ];
        names.resize(THRESHOLD, "Zulu");
        let mut rows = vec![BrowseItem::AllArtists, BrowseItem::Compilations];
        rows.extend(names.into_iter().map(|name| BrowseItem::Artist {
            title: name.into(),
            key: name.into(),
            thumb: None,
            is_placeholder: false,
        }));
        state
            .artist_nav
            .columns
            .push(BrowseColumn::new("Artists", rows));
        assert_eq!(
            sections(&state, 0)
                .iter()
                .map(|s| s.letter)
                .collect::<String>(),
            "%0ABZ"
        );
        assert_eq!(letter_position(&state, 0, 'B', false), Some(6));
        state.artist_nav.columns[0].sort_mode = super::super::state::ColumnSortMode::Shuffled;
        assert!(!visible(&state, 0));
    }

    #[test]
    fn album_and_playlist_order_have_no_alphabet_rail_until_sorted_by_title() {
        use super::super::state::{ColumnSortMode, PlayAllRow};
        let mut state = AppState::new();
        let tracks = vec![crate::library::models::Track::default(); THRESHOLD];
        state.artist_nav.columns.push(BrowseColumn::new_with_tracks(
            "Tracks",
            BrowseItem::from_tracks(&tracks),
            tracks,
        ));
        for row in [
            PlayAllRow::Album {
                rating_key: "a".into(),
                title: "Album".into(),
            },
            PlayAllRow::Playlist {
                rating_key: "p".into(),
                title: "Playlist".into(),
            },
        ] {
            state.artist_nav.columns[0].play_all_row = Some(row);
            for (mode, expected) in [
                (ColumnSortMode::Default, false),
                (ColumnSortMode::ByTitle, true),
                (ColumnSortMode::Shuffled, false),
            ] {
                state.artist_nav.columns[0].sort_mode = mode;
                assert_eq!(visible(&state, 0), expected);
            }
        }
    }

    #[test]
    fn alphabet_jump_highlights_and_establishes_the_second_letter_range() {
        let mut state = AppState::new();
        let rows = ["Air", "Alvvays", "The Alarm", "M83", "McCoy", "Midlake"]
            .into_iter()
            .map(|title| BrowseItem::Artist {
                key: title.into(),
                title: title.into(),
                thumb: None,
                is_placeholder: false,
            })
            .collect();
        state
            .artist_nav
            .columns
            .push(BrowseColumn::new("Artists", rows));
        assert!(jump(&mut state, 0, 'm', false));
        assert_eq!(state.artist_nav.columns[0].selected_index, 3);
        assert!(jump(&mut state, 0, 'i', true));
        assert_eq!(state.artist_nav.columns[0].selected_index, 5);
        assert!(!jump(&mut state, 0, 'l', true));
    }
}
