//! Search popup key handling.

use crate::app::action::*;
use crossterm::event::{self, KeyCode, KeyModifiers};

use crate::app::Action;
use crate::app::AppState;
use crate::app::presentation::search_result_count;
use crate::app::state::SearchFocus;

/// Handle search popup keys (Ctrl+F floating dialog).
pub(super) fn handle_search_keys(key: event::KeyEvent, state: &mut AppState) -> Vec<Action> {
    // Clear mouse scroll pin on any keyboard navigation
    state.scroll.search = None;
    // Handle Ctrl+E / Ctrl+Shift+E before other keys
    if key.modifiers.contains(KeyModifiers::CONTROL)
        && let KeyCode::Char('e') = key.code
    {
        if key.modifiers.contains(KeyModifiers::SHIFT) {
            // Ctrl+Shift+E: insert NEXT in queue after current track
            return vec![QueueAction::EnqueueSearchResultNext.into()];
        } else {
            // Ctrl+E: add to END of queue
            return vec![QueueAction::EnqueueSearchResult.into()];
        }
    }

    match key.code {
        KeyCode::Esc => {
            state.search.query.clear();
            state.search.results = None;
            state.search.focus = SearchFocus::Input;
            vec![SearchAction::CloseSearchPopup.into()]
        }
        KeyCode::Enter => {
            match state.search.focus {
                SearchFocus::Input => vec![SearchAction::SubmitSearch.into()],
                SearchFocus::Results => {
                    // Enter: navigate to the selected result in library
                    vec![SearchAction::SelectSearchResult.into()]
                }
            }
        }
        KeyCode::Down => {
            match state.search.focus {
                SearchFocus::Input => {
                    // Move focus to results if we have any
                    if search_result_count(state) > 0 {
                        state.search.focus = SearchFocus::Results;
                        state.list_state.search_item_index = 0;
                    }
                    vec![]
                }
                SearchFocus::Results => {
                    // Navigate down in results
                    let total = search_result_count(state);
                    if total > 0 && state.list_state.search_item_index + 1 < total {
                        state.list_state.search_item_index += 1;
                    }
                    vec![]
                }
            }
        }
        KeyCode::Up => {
            match state.search.focus {
                SearchFocus::Input => vec![],
                SearchFocus::Results => {
                    if state.list_state.search_item_index == 0 {
                        // Back to input
                        state.search.focus = SearchFocus::Input;
                    } else {
                        state.list_state.search_item_index -= 1;
                    }
                    vec![]
                }
            }
        }
        KeyCode::Delete
            if state.search.query.is_empty() && state.search.focus == SearchFocus::Results =>
        {
            state
                .search
                .recent
                .get(state.list_state.search_item_index)
                .map(|r| SettingsAction::RemoveRecentSearchResult(Box::new(r.clone())).into())
                .into_iter()
                .collect()
        }
        KeyCode::Backspace => {
            let mut query = state.search.query.clone();
            query.pop();
            vec![SearchAction::SetSearchQuery(query).into()]
        }
        KeyCode::Char(c)
            if !key
                .modifiers
                .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SUPER) =>
        {
            let mut query = state.search.query.clone();
            query.push(c);
            vec![SearchAction::SetSearchQuery(query).into()]
        }
        _ => vec![],
    }
}
