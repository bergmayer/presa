//! Sort popup key handling (Ctrl+S).

use crate::app::action::*;
use crossterm::event::{KeyCode, KeyEvent};

use crate::app::Action;
use crate::app::AppState;

use crate::app::view_options as options;

/// Handle keys when sort popup is active.
pub(super) fn handle_sort_popup_keys(key: KeyEvent, state: &mut AppState) -> Vec<Action> {
    let popup = match state.popups.sort() {
        Some(p) => p,
        None => return vec![],
    };

    let index = popup.column_idx;
    let selected = popup.selected_index;
    let slider = options::artwork_size_available(state, index);
    let count = popup.options.len()
        + usize::from(slider)
        + usize::from(options::artist_refresh(state, index).is_some());
    match key.code {
        KeyCode::Esc => return vec![SearchAction::CloseSortPopup.into()],
        KeyCode::Up | KeyCode::Down => {
            let next = if key.code == KeyCode::Up {
                selected.saturating_sub(1)
            } else {
                (selected + 1).min(count.saturating_sub(1))
            };
            state.popups.sort_mut().unwrap().selected_index = next;
        }
        KeyCode::Left | KeyCode::Right if slider && selected == popup.options.len() => {
            let size = options::artwork_size(state, index);
            let next = if key.code == KeyCode::Left {
                size.saturating_sub(1)
            } else {
                (size + 1).min(options::MAX_GRID_ARTWORK_SIZE)
            };
            return options::artwork_size_action(state, index, next)
                .into_iter()
                .collect();
        }
        KeyCode::Enter | KeyCode::Char(' ') => return apply_selected_option(state),
        _ => {}
    }
    vec![]
}

/// Apply the currently selected sort popup option.
/// Used by both keyboard (Enter/Space) and mouse click handlers.
pub fn apply_selected_option(state: &mut AppState) -> Vec<Action> {
    let Some(popup) = state.popups.sort() else {
        return vec![];
    };
    let index = popup.column_idx;
    if let Some(option) = popup.options.get(popup.selected_index).copied() {
        return options::apply(state, index, option);
    }
    let refresh_index =
        popup.options.len() + usize::from(options::artwork_size_available(state, index));
    if popup.selected_index == refresh_index {
        return options::artist_refresh(state, index).into_iter().collect();
    }
    vec![]
}
