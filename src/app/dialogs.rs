//! Submit shared input and confirmation dialogs from any frontend.
use super::{Action, AppState, action::*, state::ConfirmAction};

/// Resolve an answer from a frontend that rendered a particular confirmation.
pub fn answer(state: &mut AppState, instance: u64, accept: bool) -> Vec<Action> {
    if state.popups.confirmation_instance() != Some(instance) {
        return vec![];
    }
    state
        .popups
        .take_confirm_dialog()
        .map(|dialog| confirm(state, dialog.on_confirm, accept))
        .unwrap_or_default()
}

pub fn confirm(state: &mut AppState, action: ConfirmAction, accept: bool) -> Vec<Action> {
    if !accept {
        super::sources::dialogs::restore_parent(state);
        return vec![];
    }
    match action {
        ConfirmAction::RefreshCache => super::handlers::helpers::refresh_current_view(state),
        ConfirmAction::ClearSourceCache(choice) => {
            vec![SettingsAction::ClearSourceCache(choice).into()]
        }
        ConfirmAction::ClearArtworkCache(choice) => {
            vec![SettingsAction::ClearArtworkCache(choice).into()]
        }

        ConfirmAction::RemoveFolder(id) => vec![Action::Source(
            crate::app::sources::SourceAction::Remove(id),
        )],

        ConfirmAction::NavidromeDeletePlaylist(id) => {
            vec![
                crate::app::sources::navidrome::NavAction::Command(
                    crate::app::sources::navidrome::commands::Command::DeletePlaylist(id),
                )
                .into(),
            ]
        }
        ConfirmAction::NavidromeReplacePlaylist(id) => {
            vec![
                crate::app::sources::navidrome::NavAction::Command(
                    crate::app::sources::navidrome::commands::Command::ReplacePlaylist(id),
                )
                .into(),
            ]
        }
        ConfirmAction::RemoveNavidrome(id) => {
            vec![crate::app::sources::navidrome::NavAction::Remove(id).into()]
        }

        ConfirmAction::RemoveAlbumDownload { generation, key } => {
            if generation == state.library_generation {
                vec![super::downloads::Command::RemoveAlbum(key).into()]
            } else {
                vec![]
            }
        }
        ConfirmAction::Quit => vec![SystemAction::Quit.into()],
    }
}

pub fn submit_input(state: &mut AppState) -> Vec<Action> {
    let Some(dialog) = state.popups.input_dialog() else {
        return vec![];
    };
    if matches!(
        dialog.action_type,
        crate::app::state::InputDialogAction::CreatePlaylist { .. }
    ) && dialog.input.as_str().trim().is_empty()
    {
        return vec![];
    }
    // Confirm dialog
    let input = dialog.input.clone();
    let action_type = dialog.action_type.clone();
    state.popups.set_input_dialog(None);
    let input = input.to_string();
    match action_type {
        super::state::InputDialogAction::PlayerPlaylistFilter => {
            state.player_sync.playlist_query = input;
            vec![]
        }
        super::state::InputDialogAction::PlayerName {
            volume_uuid,
            source_id,
        } => {
            let name = input.trim().to_owned();
            state
                .popups
                .set_input_dialog(Some(super::state::InputDialog {
                    title: "Server playlist".into(),
                    input: format!("Sync: {name}").into(),
                    action_type: super::state::InputDialogAction::PlayerPlaylist {
                        volume_uuid,
                        source_id,
                        name,
                    },
                }));
            vec![]
        }
        super::state::InputDialogAction::PlayerPlaylist {
            volume_uuid,
            source_id,
            name,
        } => vec![
            super::player_sync::Command::Link {
                volume_uuid,
                source_id,
                name,
                playlist: input,
            }
            .into(),
        ],

        crate::app::state::InputDialogAction::SinglesTrackLimit => {
            match input.trim().parse::<u32>() {
                Ok(limit) => vec![SettingsAction::SetSinglesTrackLimit(limit).into()],
                Err(_) => {
                    state.set_error("Enter a whole number for the Singles track limit".into());
                    vec![]
                }
            }
        }
        crate::app::state::InputDialogAction::AudioMuseSearch(feature) => {
            vec![
                crate::app::sources::audiomuse::Command::Search {
                    feature,
                    query: input,
                }
                .into(),
            ]
        }
        crate::app::state::InputDialogAction::CreatePlaylist {
            generation,
            addition,
        } => {
            vec![
                crate::app::sources::navidrome::NavAction::Command(
                    crate::app::sources::navidrome::commands::Command::CreatePlaylist {
                        generation,
                        addition,
                        name: input.trim().to_owned(),
                    },
                )
                .into(),
            ]
        }
        crate::app::state::InputDialogAction::NavidromePlaylistName { id } => {
            vec![
                crate::app::sources::navidrome::NavAction::Command(
                    crate::app::sources::navidrome::commands::Command::SetPlaylistName {
                        id,
                        name: input,
                    },
                )
                .into(),
            ]
        }
        crate::app::state::InputDialogAction::NavidromeName(id) => {
            vec![crate::app::sources::navidrome::NavAction::Rename { id, name: input }.into()]
        }
        crate::app::state::InputDialogAction::FolderLocation => {
            vec![Action::Source(
                crate::app::sources::SourceAction::AddLocation(input),
            )]
        }
        crate::app::state::InputDialogAction::FolderName(id) => {
            vec![Action::Source(crate::app::sources::SourceAction::Rename {
                id,
                name: input,
            })]
        }
        crate::app::state::InputDialogAction::SaveDescriptionPlaylist {
            library_key,
            tracks,
        } => {
            vec![
                crate::app::sources::audiomuse::Command::SavePlaylist {
                    library_key,
                    tracks,
                    name: input,
                }
                .into(),
            ]
        }
        crate::app::state::InputDialogAction::ImportPlaylist { generation } => {
            vec![
                QueueAction::ImportPlaylist {
                    generation,
                    path: input.into(),
                }
                .into(),
            ]
        }
        crate::app::state::InputDialogAction::ExportPlaylist {
            generation,
            contents,
            ..
        } => {
            vec![
                QueueAction::ExportPlaylist {
                    generation,
                    contents,
                    path: std::path::PathBuf::from(input),
                }
                .into(),
            ]
        }
        crate::app::state::InputDialogAction::SavePlaylist => {
            vec![QueueAction::SaveQueueAsPlaylist(input).into()]
        }
    }
}
