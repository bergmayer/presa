//! Sort popup key handling (Ctrl+S).

use crate::app::action::*;
use crossterm::event::{KeyCode, KeyEvent};

use crate::app::Action;
use crate::app::AppState;

/// Handle keys when sort popup is active.
pub(super) fn handle_sort_popup_keys(key: KeyEvent, state: &mut AppState) -> Vec<Action> {
    let popup = match state.popups.sort_mut() {
        Some(p) => p,
        None => return vec![],
    };

    match key.code {
        KeyCode::Esc => {
            return vec![SearchAction::CloseSortPopup.into()];
        }
        KeyCode::Up if popup.selected_index > 0 => {
            popup.selected_index -= 1;
        }
        KeyCode::Down if popup.selected_index + 1 < popup.options.len() => {
            popup.selected_index += 1;
        }
        KeyCode::Enter | KeyCode::Char(' ') => {
            return apply_selected_option(state);
        }
        _ => {
            // Absorb all other keys while popup is open
        }
    }
    vec![]
}

/// Apply the currently selected sort popup option.
/// Used by both keyboard (Enter/Space) and mouse click handlers.
pub fn apply_selected_option(state: &mut AppState) -> Vec<Action> {
    let (option, col_idx) = match state.popups.sort() {
        Some(p) => (p.options[p.selected_index], p.column_idx),
        None => return vec![],
    };

    crate::app::view_options::apply(state, col_idx, option)
}
