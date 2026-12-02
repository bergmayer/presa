# Reproduction fixtures for the November 30 architecture audit

This appendix contains the nine Rust probes used in the [audit and handoff](ARCHITECTURE_AUDIT_2026-11-30.md). They ran against the working source with the mobile feature enabled, silent audio, temporary storage and isolated XDG directories. The assertions capture the **observed bugs**. For an implementation patch, take the relevant setup, assert the intended outcome, see it fail, and then fix it.

These are historical probes for the pre-implementation working tree. The live
command schema and expected outcomes changed during implementation. Current
regressions are in the mobile, downloads, and source tests.

The module belongs at the end of a temporary copy of `src/mobile/mod.rs` when reproducing the audit. From a checkout containing that module, run `cargo test --locked --no-default-features --features mobile --lib audit_observations`. The two modal probes inspect returned actions. They never execute a deletion or import. The orphan fixture constructs the post-rename disk state directly. The filter probe catches the expected panic so the other probes can complete.

```rust
#[cfg(test)]
mod audit_observations {
    use super::*;
    use crate::app::{AppState, Event, PlayStatus, action::*, state::*};
    use commands::{Adapter, Command};
    fn input(s: &mut AppState, value: Value) -> Vec<crate::app::Action> {
        Adapter::default().handle(serde_json::from_value::<Command>(value).unwrap(), s)
    }
    #[tokio::test]
    async fn buffering_pause_then_decoder_ready() {
        let mut s = AppState::new();
        s.playback.status = PlayStatus::Buffering;
        s.playback.request_id = 42;
        assert!(input(&mut s, json!({"type":"transport","operation":"pause"})).is_empty());
        let (tx, _) = mpsc::channel(64);
        let event =
            Event::Playback(crate::app::event::PlaybackEvent::BufferingEnd { playback_id: 42 });
        crate::app::dispatch::handle_core_event(event, &mut s, &tx);
        assert_eq!(s.playback.status, PlayStatus::Playing);
    }
    #[tokio::test]
    async fn pop_then_late_genre_result() {
        let mut s = AppState::new();
        let (tx, _) = mpsc::channel(64);
        s.browse_category = BrowseCategory::AlbumGenres;
        s.library_navigation = commands::LibraryNavigation::Columns(None);
        s.tag_nav.columns = vec![
            BrowseColumn::new("Genres", vec![]),
            BrowseColumn::new("Albums", vec![]),
        ];
        s.tag_nav_request_id = 7;
        input(&mut s, json!({"type":"pop","depth":1}));
        assert_eq!(s.tag_nav.columns.len(), 1);
        let action = MillerAction::GenreAlbumsForMillerLoaded {
            request_id: 7,
            genre_name: "Old".into(),
            replace_child: false,
            result: Ok(vec![]),
        };
        crate::app::handlers::dispatch_miller::dispatch(
            &tx,
            action,
            &mut s,
            &mut AudioPlayer::new_without_audio(),
        )
        .unwrap();
        assert_eq!(s.tag_nav.columns.len(), 2);
    }
    #[test]
    fn confirm_after_replacement() {
        let mut s = AppState::new();
        for name in ["A", "B"] {
            s.popups.set_confirm_dialog(Some(ConfirmDialog {
                title: name.into(),
                message: String::new(),
                selected_yes: false,
                on_confirm: ConfirmAction::RemoveFolder(name.into()),
            }));
        }
        let result = input(&mut s, json!({"type":"confirm","accept":true}));
        assert!(
            matches!(result.as_slice(),[crate::app::Action::Source(crate::app::sources::SourceAction::Remove(id))] if id=="B")
        );
    }
    #[test]
    fn modal_picker_old_completion_applies_to_new_form() {
        let mut s = AppState::new();
        s.popups.set_input_dialog(Some(InputDialog {
            title: "Import B".into(),
            input: Default::default(),
            action_type: InputDialogAction::ImportPlaylist {
                generation: s.library_generation,
            },
        }));
        let generation = s.library_generation;
        let result = input(
            &mut s,
            json!({"type":"playlist_file_picked","generation":generation,"path":"old-A.m3u"}),
        );
        assert!(
            matches!(result.as_slice(),[crate::app::Action::Queue(QueueAction::ImportPlaylist{path,..})] if path.to_str()==Some("old-A.m3u"))
        );
        assert!(s.popups.input_dialog().is_none());
    }
    #[tokio::test]
    async fn shared_worker_failure_has_no_error() {
        let mut s = AppState::new();
        let (tx, _) = mpsc::channel(64);
        let actions = crate::app::dispatch::handle_core_event(
            Event::WorkerFailed("fixture".into()),
            &mut s,
            &tx,
        );
        assert!(actions.is_empty() && s.notifications.last_error.is_none());
    }

    #[tokio::test]
    async fn folder_refresh_reopens_closed_child() {
        use crate::app::sources::{ActiveSource, FileAction};
        use crate::library::folder::{FolderColumn, FolderItem, FolderNavigationState};
        let mut session = Session::with_audio(Default::default(), AudioPlayer::new_without_audio());
        let s = &mut session.state;
        s.sources.active = ActiveSource::Folder("local".into());
        s.browse_category = BrowseCategory::Folders;
        s.library_navigation = commands::LibraryNavigation::Columns(None);
        s.category_column_focused = false;
        s.folder_state = Some(FolderNavigationState::with_root(
            "local".into(),
            FolderColumn::new(
                None,
                "root".into(),
                vec![FolderItem::folder("child".into(), "child".into())],
            ),
        ));
        s.folder_state
            .as_mut()
            .unwrap()
            .columns
            .push(FolderColumn::new(
                Some("child".into()),
                "child".into(),
                vec![],
            ));
        let action = FileAction::Listed {
            generation: s.library_generation,
            id: s.sources.list_id,
            path: "child".into(),
            column: 1,
            refreshing: false,
            result: Ok(vec![]),
        };
        input(s, json!({"type":"pop","depth":1}));
        assert_eq!(s.folder_state.as_ref().unwrap().columns.len(), 1);
        session.dispatch(action.into()).await.unwrap();
        assert_eq!(
            session.state.folder_state.as_ref().unwrap().columns.len(),
            2
        );
    }
    #[tokio::test]
    async fn clear_holds_dispatch_until_disk_lock_released() {
        use crate::app::downloads;
        let root = tempfile::tempdir().unwrap();
        let mut session = Session::with_audio(Default::default(), AudioPlayer::new_without_audio());
        session.state.downloads.store =
            crate::services::downloads::Store::load(root.path().into()).unwrap();
        let lock = std::fs::File::create(root.path().join("downloads.lock")).unwrap();
        fs4::fs_std::FileExt::lock_exclusive(&lock).unwrap();
        let mut op = Box::pin(session.dispatch(downloads::Command::Clear.into()));
        assert!(
            tokio::time::timeout(Duration::from_millis(100), &mut op)
                .await
                .is_err()
        );
        drop(lock);
        op.await.unwrap();
    }
    #[test]
    fn clear_cannot_recover_install_interrupted_before_index_commit() {
        use crate::services::downloads::Store;
        let root = tempfile::tempdir().unwrap();
        let id = "a".repeat(32);
        let dest = root.path().join(&id);
        std::fs::create_dir(&dest).unwrap();
        std::fs::write(dest.join(".textamp-download"), &id).unwrap();
        std::fs::write(dest.join("audio"), b"data").unwrap();
        let mut store = Store::load(root.path().into()).unwrap();
        assert_eq!(store.size(), 0);
        store.clear().unwrap();
        assert!(dest.join("audio").is_file());
    }

    #[tokio::test]
    async fn refreshed_folder_panics_when_its_filtered_row_is_gone() {
        use crate::app::sources::{ActiveSource, FileAction};
        use crate::library::folder::{FolderColumn, FolderItem, FolderNavigationState};
        let mut session = Session::with_audio(Default::default(), AudioPlayer::new_without_audio());
        let s = &mut session.state;
        s.sources.active = ActiveSource::Folder("fixture".into());
        s.browse_category = BrowseCategory::Folders;
        s.library_navigation = commands::LibraryNavigation::Columns(None);
        s.category_column_focused = false;
        s.folder_state = Some(FolderNavigationState::with_root(
            "fixture".into(),
            FolderColumn::new(
                None,
                "root".into(),
                vec![FolderItem::folder("match".into(), "match".into())],
            ),
        ));
        s.list_filter.active = true;
        s.list_filter.column = 0;
        s.list_filter.category = BrowseCategory::Folders;
        s.list_filter.query = "match".into();
        s.list_filter.results = Some(crate::services::ListFilterResults {
            matched_indices: vec![0],
            total_matches: 1,
            has_more: false,
        });
        let action = FileAction::Listed {
            generation: s.library_generation,
            id: s.sources.list_id,
            path: "".into(),
            column: 0,
            refreshing: false,
            result: Ok(vec![]),
        };
        session.dispatch(action.into()).await.unwrap();
        let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            projection::model(
                &session.state,
                &mut Adapter::default(),
                &mut projection::Assets::default(),
            )
        }))
        .is_err();
        assert!(panicked);
    }
}
```
