//! List navigation, scrolling, pagination, and filter selection.

use crate::app::AppState;
use crate::app::state::{Focus, View};

/// Calculate the scroll offset to keep the selected item centered.
pub fn calc_scroll_offset(selected: usize, viewport_height: usize, total_items: usize) -> usize {
    crate::services::NavigationService::calc_scroll_offset(selected, viewport_height, total_items)
}

pub fn adjust_list_index(state: &mut AppState, delta: isize) {
    update_list_index(state, |current, len| {
        crate::services::NavigationService::adjust_index(current, delta, len)
    });
}

pub fn set_list_index(state: &mut AppState, target: isize) {
    update_list_index(state, |_, len| {
        crate::services::NavigationService::set_index(target, len)
    });
}

fn update_list_index(state: &mut AppState, update: impl FnOnce(usize, usize) -> usize) {
    match state.view {
        View::Browse if state.focus == Focus::Left => {
            state.set_category_index(update(state.category_index(), state.category_len()));
        }
        View::NowPlaying => {
            state.list_state.queue_index =
                update(state.list_state.queue_index, state.playback_tracks().len());
        }
        View::Similar => {
            let len = state.similar.item_count();
            state.list_state.similar_index = update(state.list_state.similar_index, len);
        }
        View::Related => {
            state.list_state.related_index = update(
                state.list_state.related_index,
                related_flat_count(&state.related.groups),
            );
        }
        _ => {}
    }
}

/// Count total flat items in related groups (1 header + N albums per group).
pub fn related_flat_count(groups: &[crate::app::state::RelatedArtistGroup]) -> usize {
    groups.iter().map(|g| 1 + g.albums.len()).sum()
}

/// Resolve flat index into (group_idx, is_header, album_idx_within_group).
pub fn related_flat_resolve(
    groups: &[crate::app::state::RelatedArtistGroup],
    flat_idx: usize,
) -> Option<(usize, bool, usize)> {
    let mut offset = 0;
    for (gi, group) in groups.iter().enumerate() {
        let group_size = 1 + group.albums.len();
        if flat_idx < offset + group_size {
            let local = flat_idx - offset;
            if local == 0 {
                return Some((gi, true, 0));
            } else {
                return Some((gi, false, local - 1));
            }
        }
        offset += group_size;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::state::BrowseCategory;
    use crate::app::state::{RelatedArtistGroup, SimilarMode};
    use crate::library::models::{Album, Artist, Track};

    fn make_track(key: &str, title: &str) -> Track {
        Track {
            rating_key: key.to_string(),
            title: title.to_string(),
            ..Default::default()
        }
    }

    fn make_artist(key: &str, title: &str) -> Artist {
        Artist {
            rating_key: key.to_string(),
            title: title.to_string(),
            ..Default::default()
        }
    }

    fn make_album(key: &str, title: &str) -> Album {
        Album {
            rating_key: key.to_string(),
            title: title.to_string(),
            ..Default::default()
        }
    }

    // --- adjust_list_index tests ---

    #[test]
    fn adjust_queue_index_down() {
        let mut state = AppState::new();
        state.view = View::NowPlaying;
        state.queue.tracks = vec![
            make_track("1", "A"),
            make_track("2", "B"),
            make_track("3", "C"),
        ];
        state.list_state.queue_index = 0;

        adjust_list_index(&mut state, 1);
        assert_eq!(state.list_state.queue_index, 1);

        adjust_list_index(&mut state, 1);
        assert_eq!(state.list_state.queue_index, 2);
    }

    #[test]
    fn adjust_queue_index_up() {
        let mut state = AppState::new();
        state.view = View::NowPlaying;
        state.queue.tracks = vec![
            make_track("1", "A"),
            make_track("2", "B"),
            make_track("3", "C"),
        ];
        state.list_state.queue_index = 2;

        adjust_list_index(&mut state, -1);
        assert_eq!(state.list_state.queue_index, 1);
    }

    #[test]
    fn adjust_queue_clamps_at_boundaries() {
        let mut state = AppState::new();
        state.view = View::NowPlaying;
        state.queue.tracks = vec![make_track("1", "A"), make_track("2", "B")];
        state.list_state.queue_index = 0;

        // Clamp at top
        adjust_list_index(&mut state, -5);
        assert_eq!(state.list_state.queue_index, 0);

        // Clamp at bottom
        adjust_list_index(&mut state, 100);
        assert_eq!(state.list_state.queue_index, 1);
    }

    #[test]
    fn adjust_queue_empty_is_noop() {
        let mut state = AppState::new();
        state.view = View::NowPlaying;
        // queue is empty

        adjust_list_index(&mut state, 1);
        assert_eq!(state.list_state.queue_index, 0);
    }

    #[test]
    fn adjust_similar_albums() {
        let mut state = AppState::new();
        state.view = View::Similar;
        state.similar.mode = SimilarMode::Albums;
        state.similar.albums = vec![
            make_album("1", "A"),
            make_album("2", "B"),
            make_album("3", "C"),
        ];
        state.list_state.similar_index = 0;

        adjust_list_index(&mut state, 2);
        assert_eq!(state.list_state.similar_index, 2);

        // Clamp at end
        adjust_list_index(&mut state, 5);
        assert_eq!(state.list_state.similar_index, 2);
    }

    #[test]
    fn adjust_similar_tracks() {
        let mut state = AppState::new();
        state.view = View::Similar;
        state.similar.mode = SimilarMode::Tracks;
        state.similar.tracks = vec![make_track("1", "A"), make_track("2", "B")];
        state.list_state.similar_index = 1;

        adjust_list_index(&mut state, -1);
        assert_eq!(state.list_state.similar_index, 0);
    }

    #[test]
    fn adjust_browse_left_category() {
        let mut state = AppState::new();
        state.view = View::Browse;
        state.focus = Focus::Left;
        state.set_browse_category(BrowseCategory::Library, false);
        state.library.artists = std::sync::Arc::new(vec![
            make_artist("1", "A"),
            make_artist("2", "B"),
            make_artist("3", "C"),
        ]);
        state.list_state.artists_index = 0;

        adjust_list_index(&mut state, 1);
        assert_eq!(state.list_state.artists_index, 1);
    }

    // --- set_list_index tests ---

    #[test]
    fn set_list_index_routes_to_the_queue_and_clamps_to_its_ends() {
        let mut state = AppState::new();
        state.view = View::NowPlaying;
        state.queue.tracks = vec![
            make_track("1", "A"),
            make_track("2", "B"),
            make_track("3", "C"),
        ];
        state.list_state.queue_index = 0;
        set_list_index(&mut state, 2);
        assert_eq!(state.list_state.queue_index, 2);
        set_list_index(&mut state, isize::MAX);
        assert_eq!(state.list_state.queue_index, 2);
        set_list_index(&mut state, 0);
        assert_eq!(state.list_state.queue_index, 0);
    }

    // --- related_flat_count / related_flat_resolve tests ---

    fn make_related_groups() -> Vec<RelatedArtistGroup> {
        vec![
            RelatedArtistGroup {
                artist: make_artist("a1", "Artist 1"),
                albums: vec![make_album("al1", "Album 1"), make_album("al2", "Album 2")],
            },
            RelatedArtistGroup {
                artist: make_artist("a2", "Artist 2"),
                albums: vec![make_album("al3", "Album 3")],
            },
        ]
    }

    #[test]
    fn related_flat_count_sums_correctly() {
        let groups = make_related_groups();
        // Group 1: 1 header + 2 albums = 3
        // Group 2: 1 header + 1 album = 2
        assert_eq!(related_flat_count(&groups), 5);
    }

    #[test]
    fn related_flat_resolve_header_and_albums() {
        let groups = make_related_groups();

        // Index 0 = header of group 0
        assert_eq!(related_flat_resolve(&groups, 0), Some((0, true, 0)));
        // Index 1 = first album of group 0
        assert_eq!(related_flat_resolve(&groups, 1), Some((0, false, 0)));
        // Index 2 = second album of group 0
        assert_eq!(related_flat_resolve(&groups, 2), Some((0, false, 1)));
        // Index 3 = header of group 1
        assert_eq!(related_flat_resolve(&groups, 3), Some((1, true, 0)));
        // Index 4 = first album of group 1
        assert_eq!(related_flat_resolve(&groups, 4), Some((1, false, 0)));
        // Index 5 = out of bounds
        assert_eq!(related_flat_resolve(&groups, 5), None);
    }

    #[test]
    fn related_flat_empty_groups() {
        let groups: Vec<RelatedArtistGroup> = vec![];
        assert_eq!(related_flat_count(&groups), 0);
        assert_eq!(related_flat_resolve(&groups, 0), None);
    }
}
