//! Settings dialog and connection editor.
use super::connection::Draft;
use super::*;
use crate::app::settings_transfer::Progress;
use crate::app::sources::{
    LibraryChoice,
    dialogs::{ServerForm, WebdavForm},
};
use crate::library::FolderLocation;
use gpui_kit::component::{
    Disableable, IndexPath, Sizable, WindowExt,
    alert::Alert,
    button::ButtonVariants,
    form::{Field, Form},
    input::{Input, InputState},
    list::{List, ListEvent, ListState},
};
use tokio::sync::watch;
use uuid::Uuid;

gpui_kit::actions!(desktop_settings, [CloseSettings, SaveConnectionForm]);
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Server,
    Webdav,
    Local,
}

#[derive(Clone, Copy)]
enum RestoreReason {
    Initial,
    Resume,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RequestOwnership {
    Editor,
    Transferred,
    Closed,
}

pub(super) struct ConnectionSettings {
    registration: std::rc::Weak<std::cell::RefCell<Option<super::SettingsEditor>>>,
    request_ownership: RequestOwnership,
    owner: Uuid,
    draft_id: String,
    kind: Kind,
    selected: Option<LibraryChoice>,
    fields: [Entity<InputState>; 8],
    analysis: bool,
    saved: bool,
    editor_open: bool,
    commands: super::engine::CommandPort,
    snapshot: Snapshot,
    phase: Option<Progress>,
    error: Option<String>,
    focus: FocusHandle,
    pane_focus: [FocusHandle; 2],
    category_index: usize,
    category_navigation: bool,
    detail_key: Option<String>,
    activity_open: bool,
    artwork_clicks: u8,
    settings_revision: u64,
    restoring: Option<Task<()>>,
    theme_list: Entity<ListState<super::theme_preview::Choices>>,
    _theme_subscription: Subscription,
    _refresh: Task<()>,
}
impl Desktop {
    pub(super) fn open_settings(&mut self, cx: &mut Context<Self>) {
        let engine = self.engine.clone();
        let registry = self.windows.clone();
        cx.defer(move |cx| open_settings(engine, registry, cx));
    }
}

fn open_settings(engine: std::sync::Arc<Engine>, registry: super::MainWindow, cx: &mut App) {
    let commands = engine.commands.clone();
    let updates = engine.snapshot.clone();
    let existing = registry.settings_editor.borrow().clone();
    let Some(handle) = *registry.main.borrow() else {
        return;
    };
    if let Some(editor) = existing {
        let mut reuse = false;
        let _ = handle.update(cx, |_, window, cx| {
            if editor.read(cx).request_ownership != RequestOwnership::Closed {
                window.activate_window();
                let focus = editor.read(cx).focus.clone();
                focus.focus(window, cx);
                reuse = true;
            }
        });
        if reuse {
            return;
        }
        registry.settings_editor.borrow_mut().take();
    }
    let _ = handle.update(cx, |_, window, cx| {
        let entity = cx.new(|cx| {
            ConnectionSettings::new(
                std::rc::Rc::downgrade(&registry.settings_editor),
                commands.clone(),
                updates.clone(),
                window,
                cx,
            )
        });
        *registry.settings_editor.borrow_mut() = Some(entity.clone());
        let first = std::cell::Cell::new(true);
        window.open_dialog(cx, move |dialog, window, cx| {
            if first.replace(false) {
                let focus = entity.read(cx).focus.clone();
                focus.focus(window, cx);
            }
            let editor = entity.downgrade();
            dialog
                .title("Settings")
                .w((window.viewport_size().width - px(32.)).min(px(900.)))
                .margin_top(px(32.))
                .entrance(gpui_kit::component::dialog::DialogEntrance::None)
                .on_close(move |_, _, cx| {
                    let _ = editor.update(cx, |editor, cx| editor.finish_close(cx));
                })
                .child(
                    div()
                        .h((window.viewport_size().height - px(150.))
                            .min(px(720.))
                            .max(px(180.)))
                        .child(entity.clone()),
                )
        });
    });
}
impl ConnectionSettings {
    pub(super) fn handoff(&mut self, window: &mut Window, cx: &App) -> anyhow::Result<()> {
        let draft = self.stage(window, cx);
        self.commands
            .try_send(Command::StageSettings(draft))
            .map_err(|error| anyhow::anyhow!("Could not preserve Settings: {error}"))?;
        self.request_ownership = RequestOwnership::Transferred;
        Ok(())
    }
    fn new(
        registration: std::rc::Weak<std::cell::RefCell<Option<super::SettingsEditor>>>,
        commands: super::engine::CommandPort,
        updates: watch::Receiver<Snapshot>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        let fields = std::array::from_fn(|i| {
            cx.new(|cx| {
                InputState::new(window, cx)
                    .masked(i == 2 || i == 6)
                    .placeholder(match i {
                        0 => "https://music.example.com",
                        1 | 5 => "Username",
                        2 | 6 => "Password",
                        3 => "Library name (optional)",
                        4 => "https://analysis.example.com",
                        _ => "Navidrome",
                    })
            })
        });
        fields[7].update(cx, |field, cx| field.set_value("Navidrome", window, cx));
        let snapshot = updates.borrow().clone();
        let theme_list = cx.new(|cx| ListState::new(super::theme_preview::Choices, window, cx));
        theme_list.update(cx, |list, cx| {
            list.set_selected_index(
                crate::app::theme::ThemeName::all()
                    .iter()
                    .position(|name| *name == snapshot.theme)
                    .map(IndexPath::new),
                window,
                cx,
            )
        });
        let theme_subscription = cx.subscribe_in(&theme_list, window, |this, _, event, _, cx| {
            this.category_navigation = false;
            if let ListEvent::Confirm(index) = event
                && let Some(name) = crate::app::theme::ThemeName::all().get(index.row)
            {
                let _ = this.commands.try_send(Command::Preference {
                    generation: this.snapshot.generation,
                    setting: crate::app::state::TextampSetting::Theme(*name),
                });
            }
            cx.notify();
        });

        let _ = commands.try_send(Command::Action(
            crate::app::action::SettingsAction::RefreshCacheStats.into(),
        ));
        let mut updates = updates;
        let refresh = cx.spawn_in(window, async move |entity, cx| {
          while updates.changed().await.is_ok() {
            let snapshot = updates.borrow_and_update().clone();
            if cx.update(|window, cx| {
                    entity.update(cx, |this, cx| {
                            let previous=this.snapshot.presentation.active();
                            this.snapshot = snapshot;
                            if let Some(identity)=this.snapshot.presentation.identity() {this.commands.observe(identity);}

                            if previous==Some(crate::app::launch::WindowedMode::Text) && this.snapshot.presentation.active()==Some(crate::app::launch::WindowedMode::Gui) {
                                this.request_restore(RestoreReason::Resume, window, cx);
                            }

                            if let Some(status) = this
                                .snapshot
                                .connection
                                .as_ref()
                                .filter(|s| s.owner == this.owner)
                            {
                                let saved = status.phase == Progress::Saved
                                    && this.phase != Some(Progress::Saved);
                                this.phase = Some(status.phase.clone());
                                if saved {
                                    this.saved = true;
                                    this.editor_open = false;
                                    this.settings_revision += 1;
                                    this.focus.focus(window,cx);
                                    if this.kind == Kind::Local && this.selected.is_none() {
                                        let path = this.fields[0].read(cx).value();
                                        this.selected = this.snapshot.libraries.iter().find(|choice| {
                                            matches!(choice, LibraryChoice::Folder(source) if matches!(&source.location,
                                                FolderLocation::Local { path: saved } if saved.to_string_lossy() == path.as_str()))
                                        }).cloned();
                                    }
                                    for i in [2, 6] {
                                        this.fields[i].update(cx, |field, cx| {
                                            field.set_value("", window, cx)
                                        });
                                    }
                                }
                            }
                            if this.phase==Some(Progress::Checking) {
                                match &this.snapshot.settings_progress {
                                    Some(crate::app::settings_transfer::Progress::Saved)=>{this.phase=Some(Progress::Saved);this.saved=true;},
                                    Some(crate::app::settings_transfer::Progress::Failed(error))=>this.phase=Some(Progress::Failed(error.clone())),
                                    _=>{},
                                }
                            }
                            if this.snapshot.presentation.active()!=Some(crate::app::launch::WindowedMode::Text) {cx.notify();}
                    })
                })
                .is_err()
            {
                break;
            }
          }
        });
        let mut editor = Self {
            registration,
            request_ownership: RequestOwnership::Editor,
            owner: Uuid::new_v4(),
            draft_id: Uuid::new_v4().to_string(),
            kind: Kind::Server,
            selected: None,
            fields,
            analysis: false,
            saved: false,
            editor_open: false,
            commands,
            snapshot,
            phase: None,
            error: None,
            focus,
            pane_focus: [cx.focus_handle(), cx.focus_handle().tab_stop(true)],
            category_index: 0,
            category_navigation: true,
            detail_key: None,
            activity_open: false,
            artwork_clicks: 0,
            settings_revision: 0,
            restoring: None,
            theme_list,
            _theme_subscription: theme_subscription,
            _refresh: refresh,
        };
        editor.request_restore(RestoreReason::Initial, window, cx);
        editor
    }

    fn request_restore(
        &mut self,
        reason: RestoreReason,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (reply, receiver) = tokio::sync::oneshot::channel();
        if let Err(error) = self.commands.try_send(Command::ReadSettings(reply)) {
            self.error = Some(format!("Could not restore Settings: {error}"));
            cx.notify();
            return;
        }
        self.restoring = Some(cx.spawn_in(window, async move |entity, cx| {
            let Ok(draft) = receiver.await else {
                return;
            };
            let _ = cx.update(|window, cx| {
                entity.update(cx, |this, cx| {
                    if this.request_ownership != RequestOwnership::Editor {
                        return;
                    }
                    if let Some(draft) = draft {
                        this.restore_draft(draft, window, cx);
                    } else if matches!(reason, RestoreReason::Resume) {
                        this.close(window, cx);
                    }
                })
            });
        }));
    }

    fn choose(
        &mut self,
        choice: Option<LibraryChoice>,
        kind: Kind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let _ = self
            .commands
            .try_send(Command::CancelConnection(self.owner));
        self.category_index = 0;
        self.category_navigation = false;
        self.settings_revision += 1;
        self.owner = Uuid::new_v4();
        self.editor_open = true;
        self.selected = choice.clone();
        self.kind = kind;
        self.saved = false;
        self.phase = None;
        self.error = None;
        self.analysis = false;
        let mut values: [String; 8] = Default::default();
        self.draft_id = Uuid::new_v4().to_string();
        let analysis = choice
            .as_ref()
            .and_then(|c| c.artwork_key())
            .and_then(|key| self.snapshot.analysis_connections.get(&key))
            .cloned();
        match choice {
            Some(LibraryChoice::Navidrome { source, .. }) => {
                self.draft_id = source.id;
                values[0] = source.url;
                values[1] = source.username;
                values[3] = source.name;
            }
            Some(LibraryChoice::Folder(source)) => {
                self.draft_id = source.id;
                values[3] = source.name;
                match source.location {
                    FolderLocation::Local { path } => {
                        values[0] = path.to_string_lossy().into_owned()
                    }
                    FolderLocation::Webdav { url, username, .. } => {
                        values[0] = url;
                        values[1] = username.unwrap_or_default();
                    }
                }
            }
            _ => {}
        }
        values[7] = "Navidrome".into();
        if let Some(connection) = analysis {
            values[4] = connection.url;
            values[5] = connection.username;
            values[7] = connection.server;
            self.analysis = true;
        }
        for (index, (field, value)) in self.fields.iter().zip(values).enumerate() {
            field.update(cx, |field, cx| {
                field.set_value(value, window, cx);
                if index == 0 {
                    field.set_placeholder(
                        if kind == Kind::Local {
                            "/Users/you/Music"
                        } else {
                            "https://music.example.com"
                        },
                        window,
                        cx,
                    );
                }
            });
        }
        self.fields[0].read(cx).focus_handle(cx).focus(window, cx);
        cx.notify();
    }
    fn finish_close(&mut self, cx: &mut Context<Self>) {
        if self.request_ownership == RequestOwnership::Closed {
            return;
        }
        if self.request_ownership == RequestOwnership::Editor {
            let _ = self
                .commands
                .try_send(Command::CancelConnection(self.owner));
            let _ = self.commands.try_send(Command::SettingsClosed);
        }
        self.request_ownership = RequestOwnership::Closed;
        if let Some(registration) = self.registration.upgrade() {
            let belongs_to_editor = registration
                .borrow()
                .as_ref()
                .is_some_and(|editor| editor.entity_id() == cx.entity().entity_id());
            if belongs_to_editor {
                registration.borrow_mut().take();
            }
        }
    }
    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.finish_close(cx);
        window.close_dialog(cx);
    }
    fn cancel_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let _ = self
            .commands
            .try_send(Command::CancelConnection(self.owner));
        self.owner = Uuid::new_v4();
        self.editor_open = false;
        self.category_navigation = true;
        self.error = None;
        self.phase = None;
        for index in [2, 6] {
            self.fields[index].update(cx, |field, cx| field.set_value("", window, cx));
        }
        self.focus.focus(window, cx);
        cx.notify();
    }
    fn connection_draft(&self, cx: &App) -> Draft {
        let values: [String; 8] =
            std::array::from_fn(|i| self.fields[i].read(cx).value().to_string());
        match self.kind {
            Kind::Server => {
                let source = match &self.selected {
                    Some(LibraryChoice::Navidrome { source, .. }) => Some(source),
                    _ => None,
                };
                let mut form = ServerForm::new(source);
                form.source.id = self.draft_id.clone();
                for (field, value) in form.fields.iter_mut().zip(values) {
                    field.cursor = value.len();
                    field.value = value.into();
                }
                Draft::Server {
                    form: Box::new(form),
                    library: self.selected.clone(),
                }
            }
            Kind::Webdav => {
                let source = match &self.selected {
                    Some(LibraryChoice::Folder(source)) => Some(source),
                    _ => None,
                };
                let mut form = WebdavForm::new(source);
                form.source_id = self.draft_id.clone();
                form.editing = self.selected.is_some() || self.saved;
                for (i, field) in form.fields.iter_mut().enumerate() {
                    field.cursor = values[i].len();
                    field.value = values[i].clone().into();
                }
                Draft::Webdav(form)
            }
            Kind::Local => Draft::Local {
                path: values[0].clone(),
                name: values[3].clone(),
                existing_id: self.selected.as_ref().and_then(|choice| match choice {
                    LibraryChoice::Folder(source) => Some(source.id.clone()),
                    _ => None,
                }),
            },
        }
    }
    pub(super) fn stage(&self, window: &Window, cx: &App) -> crate::app::settings_transfer::Draft {
        use crate::app::sources::dialogs::Dialog;
        let focused = self
            .fields
            .iter()
            .position(|field| field.read(cx).focus_handle(cx).is_focused(window))
            .unwrap_or(0);
        let dialog = self.editor_open.then(|| match self.connection_draft(cx) {
            Draft::Server { mut form, .. } => {
                form.busy = self.phase == Some(Progress::Checking);
                form.focus = focused;
                if let Some(field) = form.fields.get_mut(focused) {
                    field.cursor = self.fields[focused]
                        .read(cx)
                        .cursor()
                        .min(field.value.len());
                    field.selected = self.fields[focused].read(cx).selected_range().len()
                        == field.value.len()
                        && !field.value.is_empty();
                }

                Dialog::Navidrome(*form)
            }
            Draft::Webdav(mut form) => {
                form.focus = focused.min(3);
                Dialog::Webdav(form)
            }
            Draft::Local {
                path,
                name,
                existing_id,
            } => {
                let mut form = crate::app::sources::dialogs::LocalForm {
                    existing_id,
                    focus: usize::from(focused == 3),
                    ..Default::default()
                };
                for (field, value) in form.fields.iter_mut().zip([path, name]) {
                    field.cursor = value.len();
                    field.value = value.into();
                }
                Dialog::Local(form)
            }
        });
        crate::app::settings_transfer::Draft {
            progress: self.phase.clone().unwrap_or_default(),
            category: self.category_index,
            item: if self.category_index == 1 && !self.category_navigation {
                self.theme_list
                    .read(cx)
                    .selected_index()
                    .map_or(0, |index| index.row)
            } else {
                0
            },
            focus: if self.category_navigation {
                crate::app::state::SettingsFocus::Sections
            } else {
                crate::app::state::SettingsFocus::Content
            },
            dialog,
        }
    }
    fn restore_draft(
        &mut self,
        draft: crate::app::settings_transfer::Draft,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use crate::app::sources::dialogs::Dialog;
        self.request_ownership = RequestOwnership::Editor;
        self.phase = Some(draft.progress.clone());
        self.category_index = draft.category;
        if draft.category == 1 && draft.item < crate::app::theme::ThemeName::all().len() {
            self.theme_list.update(cx, |list, cx| {
                list.set_selected_index(Some(IndexPath::new(draft.item)), window, cx)
            });
        }
        self.category_navigation = draft.focus == crate::app::state::SettingsFocus::Sections;
        self.settings_revision = self.settings_revision.wrapping_add(1);
        let mut values: [String; 8] = Default::default();
        let mut focused = 0;
        self.editor_open = true;
        match draft.dialog {
            Some(Dialog::Navidrome(form)) => {
                self.kind = Kind::Server;
                self.draft_id = form.source.id.clone();
                focused = form.focus.min(7);
                self.selected=self.snapshot.libraries.iter().find(|choice|matches!(choice,LibraryChoice::Navidrome {source,..} if source.id==form.source.id)).cloned();

                for (value, field) in values.iter_mut().zip(form.fields.iter()) {
                    *value = field.value.to_string();
                }
            }
            Some(Dialog::Webdav(form)) => {
                self.kind = Kind::Webdav;
                self.draft_id = form.source_id.clone();
                focused = form.focus.min(3);
                self.selected=self.snapshot.libraries.iter().find(|choice|matches!(choice,LibraryChoice::Folder(source) if source.id==form.source_id)).cloned();
                for (value, field) in values.iter_mut().zip(form.fields.iter()) {
                    *value = field.value.to_string();
                }
            }
            Some(Dialog::Local(form)) => {
                self.kind = Kind::Local;
                focused = form.focus.min(1);
                self.selected=self.snapshot.libraries.iter().find(|choice|matches!(choice,LibraryChoice::Folder(source) if Some(&source.id)==form.existing_id.as_ref())).cloned();
                values[0] = form.fields[0].value.to_string();
                values[3] = form.fields[1].value.to_string();
            }
            _ => self.editor_open = false,
        }
        for (field, value) in self.fields.iter().zip(values) {
            field.update(cx, |field, cx| field.set_value(value, window, cx));
        }
        if self.editor_open {
            self.fields[focused]
                .read(cx)
                .focus_handle(cx)
                .focus(window, cx);
        }
        cx.notify();
    }
    fn save(&mut self, cx: &mut Context<Self>) {
        if self.phase == Some(Progress::Checking) {
            return;
        }
        let draft = self.connection_draft(cx);
        match self.commands.try_send(Command::SaveConnection {
            owner: self.owner,
            draft,
        }) {
            Ok(()) => {
                self.phase = Some(Progress::Checking);
                self.error = None;
            }
            Err(_) => self.error = Some("Unable to submit the connection. Try again.".into()),
        }
        cx.notify();
    }
    fn field(&self, index: usize, label: &str, description: &str) -> Field {
        Field::new()
            .label(label.to_owned())
            .required(index == 0)
            .when(
                index == 2 && (self.selected.is_some() || self.saved),
                |field| field.description(description.to_owned()),
            )
            .child(Input::new(&self.fields[index]).disabled(
                self.phase == Some(Progress::Checking)
                    || (index == 0 && self.kind == Kind::Local && self.selected.is_some()),
            ))
    }
}
impl Drop for ConnectionSettings {
    fn drop(&mut self) {
        if self.request_ownership != RequestOwnership::Editor {
            return;
        }
        let _ = self
            .commands
            .try_send(Command::CancelConnection(self.owner));
    }
}
impl ConnectionSettings {
    fn cache_group(
        &self,
        cache: &crate::app::sources::cache::CacheLibrary,
        key: &str,
        title: String,
    ) -> gpui_kit::component::setting::SettingGroup {
        use gpui_kit::component::setting::{
            RenderOptions, SettingField, SettingGroup, SettingItem,
        };
        let mut group = SettingGroup::new().item(section_heading(title));
        let metrics = [
            ("Metadata and analysis", Some(&cache.metadata)),
            ("Downloaded artwork", Some(&cache.artwork)),
            ("Last full sync", self.snapshot.catalog_sync_dates.get(key)),
        ];
        for (label, value) in metrics {
            let Some(value) = value.cloned() else {
                continue;
            };
            group = group.item(SettingItem::new(
                label,
                SettingField::<SharedString>::element(
                    move |_: &RenderOptions, _: &mut Window, _: &mut App| {
                        gpui_kit::component::label::Label::new(value.clone())
                    },
                ),
            ));
        }
        let status = cache.status.clone();
        group = group.item(SettingItem::render(move |_, _, _| {
            gpui_kit::component::label::Label::new(status.clone())
        }));
        for (action, label) in cache.controls {
            group = group.item(self.library_action(key, action, label));
        }
        group
    }
    fn library_action(
        &self,
        key: &str,
        option: crate::app::sources::options::OptionAction,
        label: &'static str,
    ) -> gpui_kit::component::setting::SettingItem {
        let sender = self.commands.clone();
        let key = key.to_owned();
        gpui_kit::component::setting::SettingItem::render(move |_, _, _| {
            let sender = sender.clone();
            let key = key.clone();
            gpui_kit::component::h_flex().child(
                Button::new(SharedString::from(format!("{key}-{option:?}")))
                    .small()
                    .label(label)
                    .on_click(move |_, _, _| {
                        let _ = sender.try_send(Command::LibraryOption(key.clone(), option));
                    }),
            )
        })
    }
    fn editor(&self, cx: &mut Context<Self>) -> Form {
        let busy = self.phase == Some(Progress::Checking);
        let mut form = Form::horizontal()
            .small()
            .label_width(px(148.))
            .child(self.field(
                0,
                if self.kind == Kind::Local {
                    "Folder path"
                } else {
                    "Server URL"
                },
                "",
            ));
        if self.kind == Kind::Local && self.selected.is_none() {
            form = form.child(
                Field::new().label_indent(false).child(
                    Button::new("choose-library-folder")
                        .small()
                        .label("Choose Folder…")
                        .disabled(busy)
                        .on_click(cx.listener(|this, _, window, cx| {
                            let chooser = cx.prompt_for_paths(gpui_kit::PathPromptOptions {
                                files: false,
                                directories: true,
                                multiple: false,
                                prompt: Some("Choose Music Folder".into()),
                            });
                            let draft = this.owner;
                            cx.spawn_in(window, async move |entity, cx| {
                                let result = chooser.await;
                                let _ = cx.update(|window, cx| {
                                    entity.update(cx, |this, cx| {
                                        if this.owner != draft || !this.editor_open {
                                            return;
                                        }
                                        match result {
                                            Ok(Ok(Some(paths))) => {
                                                if let Some(path) = paths.first() {
                                                    this.fields[0].update(cx, |field, cx| {
                                                        field.set_value(
                                                            path.to_string_lossy().into_owned(),
                                                            window,
                                                            cx,
                                                        )
                                                    });
                                                }
                                            }
                                            Ok(Err(error)) => this.error = Some(error.to_string()),
                                            _ => {}
                                        }
                                        cx.notify();
                                    })
                                });
                            })
                            .detach();
                        })),
                ),
            );
        }
        if self.kind != Kind::Local {
            form = form.child(self.field(1, "Username", "")).child(self.field(
                2,
                "Password",
                "Leave blank to keep the saved password",
            ));
        }
        form = form.child(self.field(3, "Name", ""));
        if self.kind == Kind::Server {
            form = form.child(
                Field::new().label_indent(false).child(
                    Button::new("analysis-fields")
                        .small()
                        .ghost()
                        .small()
                        .label(if self.analysis {
                            "Hide AudioMuse connection"
                        } else {
                            "AudioMuse (optional)…"
                        })
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.analysis = !this.analysis;
                            cx.notify();
                        })),
                ),
            );
            if self.analysis {
                for (i, label) in [
                    (4, "AudioMuse URL"),
                    (5, "AudioMuse username"),
                    (6, "AudioMuse password"),
                    (7, "Music-server name in AudioMuse"),
                ] {
                    form = form.child(self.field(i, label, ""));
                }
            }
        }
        if let Some(error) = self.error.clone().or_else(|| match &self.phase {
            Some(Progress::Failed(error)) => Some(error.clone()),
            _ => None,
        }) {
            form = form.child(
                Field::new()
                    .label_indent(false)
                    .child(Alert::error("connection-error", error).small()),
            );
        } else if self.phase == Some(Progress::Saved) {
            form = form.child(
                Field::new()
                    .label_indent(false)
                    .child(Alert::success("connection-saved", "Connection saved.").small()),
            );
        } else if busy {
            form = form.child(
                Field::new()
                    .label_indent(false)
                    .description("Checking connection…"),
            );
        }
        form = form.footer(
            gpui_kit::component::h_flex()
                .gap_2()
                .child(
                    Button::new("cancel-connection")
                        .small()
                        .label(if self.saved { "Done" } else { "Cancel" })
                        .on_click(
                            cx.listener(|this, _, window, cx| this.cancel_editor(window, cx)),
                        ),
                )
                .child(
                    Button::new("save-connection")
                        .small()
                        .primary()
                        .label(if busy {
                            "Checking…"
                        } else {
                            "Save Connection"
                        })
                        .disabled(busy)
                        .on_click(cx.listener(|this, _, _, cx| this.save(cx))),
                ),
        );
        form
    }
}
fn section_heading(title: impl Into<SharedString>) -> gpui_kit::component::setting::SettingItem {
    let title = title.into();
    gpui_kit::component::setting::SettingItem::render(move |_, _, _| {
        gpui_kit::component::label::Label::new(title.clone())
            .text_size(px(12.))
            .font_weight(FontWeight::SEMIBOLD)
    })
}

impl Render for ConnectionSettings {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        use gpui_kit::component::setting::{
            SettingField, SettingGroup, SettingItem, SettingPage, Settings as KitSettings,
        };
        let owner = cx.entity().downgrade();
        let editor_owner = owner.clone();
        let editor = SettingItem::render(move |_, _, cx| {
            editor_owner
                .update(cx, |this, cx| this.editor(cx).into_any_element())
                .unwrap_or_else(|_| div().into_any_element())
        });
        use crate::app::sources::options::OptionAction;
        let mut sources = SettingGroup::new();
        for (index, choice) in self.snapshot.libraries.iter().enumerate() {
            let Some(key) = choice.artwork_key() else {
                continue;
            };
            let active = self.snapshot.active_library.as_ref() == Some(&key);
            let label = choice.label();
            let provider = choice.provider();
            let owner = owner.clone();
            sources = sources.item(SettingItem::render(move |_, _, _| {
                let owner = owner.clone();
                let key = key.clone();
                let detail = if active {
                    format!("{provider} · Active")
                } else {
                    provider.into()
                };
                Button::new(("library", index))
                    .ghost()
                    .small()
                    .w_full()
                    .debug_selector(move || format!("settings-library-{index}"))
                    .accessibility_label(format!("{label}, {detail}"))
                    .child(
                        gpui_kit::component::h_flex()
                            .w_full()
                            .justify_between()
                            .child(label.clone())
                            .child(detail),
                    )
                    .on_click(move |_, _, cx| {
                        let _ = owner.update(cx, |this, cx| {
                            this.category_navigation = false;
                            this.detail_key = Some(key.clone());
                            this.settings_revision += 1;
                            cx.notify();
                        });
                    })
            }));
        }
        let mut add = SettingGroup::new().item(section_heading("Add Library"));
        for (label, kind) in [
            ("Add Navidrome Library…", Kind::Server),
            ("Add WebDAV Library…", Kind::Webdav),
            ("Add Local Folder…", Kind::Local),
        ] {
            let owner = owner.clone();
            add = add.item(SettingItem::render(move |_, _, _| {
                let owner = owner.clone();
                gpui_kit::component::h_flex().child(
                    Button::new(SharedString::from(format!("add-{label}")))
                        .small()
                        .label(label)
                        .on_click(move |_, window, cx| {
                            let _ =
                                owner.update(cx, |this, cx| this.choose(None, kind, window, cx));
                        }),
                )
            }));
        }
        let libraries = if self.editor_open {
            SettingPage::new("Libraries").resettable(false).group(
                SettingGroup::new()
                    .item(section_heading(if self.selected.is_some() {
                        "Edit Connection"
                    } else {
                        "Add Connection"
                    }))
                    .item(editor),
            )
        } else if let Some(choice) = self
            .snapshot
            .libraries
            .iter()
            .find(|c| self.detail_key.is_some() && c.artwork_key() == self.detail_key)
        {
            let choice = choice.clone();
            let key = self.detail_key.clone().unwrap();
            let back = owner.clone();
            let back = SettingItem::render(move |_, _, _| {
                let owner = back.clone();
                gpui_kit::component::h_flex().child(
                    Button::new("back-libraries")
                        .small()
                        .debug_selector(|| "settings-back-libraries".into())
                        .icon(gpui_kit::component::IconName::ChevronLeft)
                        .label("Libraries")
                        .on_click(move |_, _, cx| {
                            let _ = owner.update(cx, |this, cx| {
                                this.detail_key = None;
                                this.settings_revision += 1;
                                cx.notify();
                            });
                        }),
                )
            });
            let mut details = SettingGroup::new()
                .item(back)
                .item(section_heading(choice.label()));
            let editor_owner = owner.clone();
            let selected = choice.clone();
            details = details.item(SettingItem::render(move |_, _, _| {
                let owner = editor_owner.clone();
                let choice = selected.clone();
                gpui_kit::component::h_flex().child(
                    Button::new("edit-library")
                        .small()
                        .label("Edit Connection…")
                        .on_click(move |_, window, cx| {
                            let _ = owner.update(cx, |this, cx| {
                                this.choose(
                                    Some(choice.clone()),
                                    connection_kind(&choice),
                                    window,
                                    cx,
                                )
                            });
                        }),
                )
            }));
            if self.snapshot.active_library.as_ref() != Some(&key) {
                details =
                    details.item(self.library_action(&key, OptionAction::Activate, "Make Active"));
            }
            if matches!(choice, LibraryChoice::Navidrome { .. }) {
                details = details.item(self.library_action(
                    &key,
                    OptionAction::AudioMuse,
                    "AudioMuse Connection…",
                ));
                let enabled = self.snapshot.sonic_enabled.contains(&key);
                let sender = self.commands.clone();
                let target = key.clone();
                details = details.item(SettingItem::new(
                    "Sonic / AI features",
                    SettingField::checkbox(
                        move |_| enabled,
                        move |_, _| {
                            let _ = sender.try_send(Command::LibraryOption(
                                target.clone(),
                                OptionAction::Sonic,
                            ));
                        },
                    ),
                ));
            }
            details = details
                .item(self.library_action(&key, OptionAction::Rename, "Rename…"))
                .item(self.library_action(&key, OptionAction::Remove, "Remove Library…"));
            let page = SettingPage::new("Libraries")
                .resettable(false)
                .group(details);
            if let Some(cache) = self
                .snapshot
                .settings_caches
                .iter()
                .find(|cache| cache.choice.artwork_key().as_ref() == Some(&key))
            {
                page.group(self.cache_group(cache, &key, "Cache".into()))
            } else {
                page
            }
        } else {
            SettingPage::new("Libraries")
                .resettable(false)
                .group(sources)
                .group(add)
        };
        let settings = KitSettings::new(SharedString::from(format!(
            "textamp-settings-{}",
            self.settings_revision
        )))
        .default_selected_index(gpui_kit::component::setting::SelectIndex {
            page_ix: self.category_index,
            group_ix: None,
        })
        .on_select({
            let owner = owner.clone();
            move |index, _, cx| {
                let _ = owner.update(cx, |this, _| {
                    if index.page_ix == 4 && this.category_index != 4 {
                        let _ = this.commands.try_send(Command::Action(
                            crate::app::action::SettingsAction::RefreshCacheStats.into(),
                        ));
                    }
                    if this.category_index != index.page_ix {
                        this.activity_open = false;
                        this.artwork_clicks = 0;
                    }
                    this.category_index = index.page_ix;
                });
            }
        })
        .sidebar_width(px(200.))
        .pane_focus(&self.pane_focus[0], &self.pane_focus[1]);
        let mut pages = Vec::new();
        for page in &self.snapshot.preferences {
            if page.page == crate::app::state::SettingsPage::Caches {
                continue;
            }
            let mut group = SettingGroup::new();
            let page_view = SettingPage::new(page.page.name()).resettable(false);
            if page.page == crate::app::state::SettingsPage::Sidebar {
                let sender = self.commands.clone();
                let limit = self.snapshot.singles_track_limit as f64;
                let mut sidebar_page = SettingPage::new("Sidebar").resettable(false).group(
                    SettingGroup::new().item(
                        SettingItem::new(
                            "Singles: maximum tracks",
                            SettingField::number_input(
                                gpui_kit::component::setting::NumberFieldOptions {
                                    min: 1.,
                                    max: crate::services::singles::MAX_LIMIT as f64,
                                    step: 1.,
                                },
                                move |_| limit,
                                move |value, _| {
                                    let _ = sender.try_send(Command::Action(
                                        crate::app::action::SettingsAction::SetSinglesTrackLimit(
                                            value as u32,
                                        )
                                        .into(),
                                    ));
                                },
                            ),
                        )
                        .description("Albums with this many tracks or fewer appear in Singles."),
                    ),
                );
                let mut groups: Vec<(&str, SettingGroup)> = Vec::new();
                for option in &self.snapshot.sidebar_options {
                    if groups
                        .last()
                        .is_none_or(|(title, _)| *title != option.group)
                    {
                        groups.push((
                            option.group,
                            if matches!(option.group, "Library" | "Playlists") {
                                SettingGroup::new()
                            } else {
                                SettingGroup::new().item(section_heading(option.group))
                            },
                        ));
                    }
                    let sender = self.commands.clone();
                    let generation = self.snapshot.generation;
                    let target = option.target;
                    let checked = option.checked;
                    let field = SettingItem::new(
                        option.label,
                        SettingField::checkbox(
                            move |_| checked,
                            move |visible, _| {
                                use super::preferences::SidebarTarget;
                                let command = match target {
                                    SidebarTarget::Root(root) => Command::LibraryRootVisibility {
                                        generation,
                                        root,
                                        visible,
                                    },
                                    SidebarTarget::Section(section) => Command::SidebarVisibility {
                                        generation,
                                        section,
                                        visible,
                                    },
                                };
                                let _ = sender.try_send(command);
                            },
                        ),
                    );
                    let (title, group) = groups.pop().expect("sidebar option group");
                    groups.push((title, group.item(field)));
                }
                for (_, group) in groups {
                    sidebar_page = sidebar_page.group(group);
                }
                pages.push(sidebar_page);
                continue;
            }
            let mut choice_groups = std::collections::HashSet::new();
            for (index, item) in page.items.iter().enumerate() {
                let sender = self.commands.clone();
                let generation = self.snapshot.generation;
                let setting = item.id;
                let field = if matches!(item.id, crate::app::state::TextampSetting::Theme(_)) {
                    if !choice_groups.insert(item.group) {
                        continue;
                    }
                    let theme_list = self.theme_list.clone();
                    let name = if self.category_navigation {
                        self.snapshot.theme
                    } else {
                        theme_list
                            .read(cx)
                            .selected_index()
                            .and_then(|index| {
                                crate::app::theme::ThemeName::all().get(index.row).copied()
                            })
                            .unwrap_or(self.snapshot.theme)
                    };
                    SettingItem::render(move |_, _, _| {
                        gpui_kit::div()
                            .w_full()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .child("Theme")
                            .child(
                                gpui_kit::div()
                                    .h(px((crate::app::theme::ThemeName::all().len() as f32 * 28.
                                        + 8.)
                                        .min(240.)))
                                    .w_full()
                                    .flex()
                                    .gap_3()
                                    .child(
                                        gpui_kit::div()
                                            .w(px(180.))
                                            .h_full()
                                            .child(List::new(&theme_list).scrollbar_visible(true)),
                                    )
                                    .child(super::theme_preview::sample(name)),
                            )
                    })
                } else if matches!(
                    item.value_kind,
                    crate::app::preferences::Value::Choice { .. }
                ) {
                    if !choice_groups.insert(item.group) {
                        continue;
                    }
                    let members: Vec<_> = page
                        .items
                        .iter()
                        .filter(|entry| {
                            entry.group == item.group
                                && matches!(
                                    entry.value_kind,
                                    crate::app::preferences::Value::Choice { .. }
                                )
                        })
                        .cloned()
                        .collect();
                    let choices = members
                        .iter()
                        .map(|entry| {
                            (
                                SharedString::from(entry.label.clone()),
                                SharedString::from(entry.label.clone()),
                            )
                        })
                        .collect();
                    let selected = SharedString::from(
                        members
                            .iter()
                            .find(|entry| entry.checked == Some(true))
                            .map(|entry| entry.label.clone())
                            .unwrap_or_default(),
                    );
                    SettingItem::new(
                        item.group,
                        SettingField::dropdown(
                            choices,
                            move |_| selected.clone(),
                            move |value, _| {
                                if let Some(entry) =
                                    members.iter().find(|entry| entry.label == value.as_ref())
                                {
                                    let _ = sender.try_send(Command::Preference {
                                        generation,
                                        setting: entry.id,
                                    });
                                }
                            },
                        ),
                    )
                } else if setting == crate::app::state::TextampSetting::Transcode {
                    let choices = crate::app::preferences::TRANSCODE_BITRATES
                        .into_iter()
                        .map(|rate| {
                            let label = if rate == 0 {
                                "Original audio".to_owned()
                            } else {
                                format!("Up to {rate} kbps")
                            };
                            (
                                SharedString::from(rate.to_string()),
                                SharedString::from(label),
                            )
                        })
                        .collect();
                    let rate = self.snapshot.transcode_kbps;
                    SettingItem::new(
                        item.label.clone(),
                        SettingField::dropdown(
                            choices,
                            move |_| SharedString::from(rate.to_string()),
                            move |value, _| {
                                if let Ok(rate) = value.parse::<u32>() {
                                    let _ = sender.try_send(Command::Action(
                                        crate::app::action::SettingsAction::SetTranscodeBitrate(
                                            rate,
                                        )
                                        .into(),
                                    ));
                                }
                            },
                        ),
                    )
                } else if let Some(checked) = item.checked {
                    SettingItem::new(
                        item.label.clone(),
                        SettingField::checkbox(
                            move |_| checked,
                            move |_, _| {
                                let _ = sender.try_send(Command::Preference {
                                    generation,
                                    setting,
                                });
                            },
                        ),
                    )
                } else {
                    let value = item.value.clone();
                    SettingItem::new(
                        item.label.clone(),
                        SettingField::<SharedString>::element(
                            move |_: &gpui_kit::component::setting::RenderOptions,
                                  _: &mut Window,
                                  _: &mut App| {
                                let sender = sender.clone();
                                Button::new(("preference", index))
                                    .small()
                                    .label(value.clone())
                                    .on_click(move |_, _, _| {
                                        let _ = sender.try_send(Command::Preference {
                                            generation,
                                            setting,
                                        });
                                    })
                            },
                        ),
                    )
                };
                let field = if item.description.is_empty() {
                    field
                } else {
                    field.description(item.description)
                };
                group = group.item(field);
            }
            if page.page == crate::app::state::SettingsPage::Themes {
                let sender = self.commands.clone();
                group = group.item(SettingItem::render(move |_, _, _| {
                    let sender = sender.clone();
                    gpui_kit::component::h_flex().child(
                        Button::new("reset-view")
                            .small()
                            .label("Reset View")
                            .on_click(move |_, _, _| {
                                let _ = sender.try_send(Command::Action(
                                    crate::app::action::SettingsAction::ResetViewPreferences.into(),
                                ));
                            }),
                    )
                }));
            }
            pages.push(page_view.group(group));
        }
        let mut caches = SettingPage::new("Caches").resettable(false);
        if self.snapshot.settings_caches.is_empty() {
            caches = caches.group(
                SettingGroup::new().item(section_heading("Add a library to see its cache.")),
            );
        }
        for cache in &self.snapshot.settings_caches {
            let Some(key) = cache.choice.artwork_key() else {
                continue;
            };
            caches = caches.group(self.cache_group(cache, &key, cache.choice.label()));
        }
        pages.push(caches);
        let about = SettingPage::new("About")
            .header_style(&gpui::StyleRefinement::default().hidden())
            .resettable(false)
            .group(
                SettingGroup::new().item(SettingItem::render(move |_, _, cx| {
                    let owner = owner.clone();
                    if let Some(editor) = owner.upgrade()
                        && editor.read(cx).activity_open
                    {
                        let history = editor.read(cx).snapshot.activity_history.clone();
                        return div()
                            .flex()
                            .flex_col()
                            .items_start()
                            .gap_3()
                            .child(
                                Button::new("activity-back")
                                    .debug_selector(|| "settings-about-back".into())
                                    .small()
                                    .icon(gpui_kit::component::IconName::ChevronLeft)
                                    .label("About")
                                    .on_click(move |_, _, cx| {
                                        let _ = owner.update(cx, |editor, cx| {
                                            editor.activity_open = false;
                                            cx.notify();
                                        });
                                    }),
                            )
                            .child("Activity Log")
                            .child(history.as_deref().unwrap_or("Loading…").to_string())
                            .into_any_element();
                    }
                    super::about::content(cx, move |event, _, cx| {
                        let _ = owner.update(cx, |editor, cx| {
                            if matches!(event, gpui::ClickEvent::Keyboard(_))
                                || crate::app::state::SettingsState::activate_artwork(
                                    &mut editor.artwork_clicks,
                                )
                            {
                                editor.artwork_clicks = 0;
                                editor.activity_open = true;
                                let _ = editor.commands.try_send(Command::Action(
                                    crate::app::action::SettingsAction::ReadActivityHistory.into(),
                                ));
                                cx.notify();
                            }
                        });
                    })
                })),
            );
        // The resizable sidebar divider separates the two panes. Spacing
        // separates each page heading from the controls below it.
        let page_header = gpui::StyleRefinement::default().border_0().pb_1();
        let settings = settings.pages(
            std::iter::once(libraries)
                .chain(pages)
                .map(|page| page.header_style(&page_header))
                .chain(std::iter::once(about)),
        );
        div()
            .debug_selector(|| "settings-content".into())
            .size_full()
            .flex()
            .flex_col()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .text_size(px(13.))
            .track_focus(&self.focus)
            .key_context("TextampSettings")
            .on_action(
                cx.listener(|this, _: &super::keyboard::NextFocus, window, cx| {
                    if window.has_active_dialog(cx) {
                        window.focus_next(cx);
                        cx.stop_propagation();
                    } else {
                        super::keyboard::step_pane_focus(
                            &this.pane_focus,
                            false,
                            false,
                            window,
                            cx,
                        );
                        this.category_navigation = false;
                    }
                }),
            )
            .on_action(
                cx.listener(|this, _: &super::keyboard::PreviousFocus, window, cx| {
                    if window.has_active_dialog(cx) {
                        window.focus_prev(cx);
                        cx.stop_propagation();
                    } else {
                        super::keyboard::step_pane_focus(&this.pane_focus, true, false, window, cx);
                        this.category_navigation = false;
                    }
                }),
            )
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                match event.keystroke.key.as_str() {
                    "f10" => {
                        this.category_navigation = true;
                        this.focus.focus(window, cx);
                        cx.notify();
                        cx.stop_propagation();
                    }
                    "up" | "down"
                        if this.category_navigation
                            && !this
                                .theme_list
                                .read(cx)
                                .focus_handle(cx)
                                .contains_focused(window, cx) =>
                    {
                        let next = if event.keystroke.key == "up" {
                            this.category_index.saturating_sub(1)
                        } else {
                            (this.category_index + 1)
                                .min(crate::app::state::SettingsState::CATEGORY_COUNT - 1)
                        };
                        if next != this.category_index {
                            this.activity_open = false;
                            this.artwork_clicks = 0;
                            this.category_index = next;
                        }
                        this.settings_revision += 1;
                        cx.notify();
                        cx.stop_propagation();
                    }
                    "enter" | "right"
                        if this.category_navigation
                            && !this
                                .theme_list
                                .read(cx)
                                .focus_handle(cx)
                                .contains_focused(window, cx) =>
                    {
                        this.category_navigation = false;
                        this.pane_focus[1].focus(window, cx);
                        window.focus_next(cx);
                        cx.stop_propagation();
                    }
                    "up" | "down"
                        if !window.has_active_dialog(cx)
                            && event.keystroke.modifiers == Modifiers::default() =>
                    {
                        super::keyboard::step_pane_focus(
                            &this.pane_focus,
                            event.keystroke.key == "up",
                            true,
                            window,
                            cx,
                        );
                    }
                    "escape"
                        if (this.category_index == 0
                            && (this.editor_open || this.detail_key.is_some()))
                            || this.activity_open
                            || !window.has_active_dialog(cx) =>
                    {
                        if this.activity_open {
                            this.activity_open = false;
                            cx.notify();
                        } else if this.category_index == 0 && this.editor_open {
                            this.cancel_editor(window, cx);
                        } else if this.category_index == 0 && this.detail_key.take().is_some() {
                            this.settings_revision += 1;
                            cx.notify();
                        } else if this.category_navigation {
                            this.close(window, cx);
                        } else {
                            this.category_navigation = true;
                            this.focus.focus(window, cx);
                        }
                        cx.stop_propagation();
                    }
                    _ => {}
                }
            }))
            .on_action(cx.listener(|this, _: &CloseSettings, window, cx| this.close(window, cx)))
            .on_action(cx.listener(|this, _: &super::CloseWindow, window, cx| {
                this.close(window, cx);
                cx.stop_propagation();
            }))
            .on_action(cx.listener(|_, _: &super::Minimize, window, cx| {
                window.minimize_window();
                cx.stop_propagation();
            }))
            .on_action(cx.listener(|this, _: &SaveConnectionForm, window, cx| {
                if this
                    .fields
                    .iter()
                    .any(|field| field.read(cx).focus_handle(cx).is_focused(window))
                {
                    this.save(cx);
                }
            }))
            .font_family(cx.theme().font_family.clone())
            .line_height(px(20.))
            .child(settings)
    }
}

fn connection_kind(choice: &LibraryChoice) -> Kind {
    match choice {
        LibraryChoice::Folder(s) if matches!(s.location, FolderLocation::Local { .. }) => {
            Kind::Local
        }
        LibraryChoice::Folder(_) => Kind::Webdav,
        _ => Kind::Server,
    }
}

#[cfg(all(test, feature = "desktop-tests"))]
mod lifecycle_tests {
    use super::{Command, ConnectionSettings, Engine, Kind, Progress, RequestOwnership, Snapshot};
    use gpui_kit::gpui::{self, AppContext, Entity, TestAppContext, VisualTestContext};

    struct Fixture<'a> {
        editor: Entity<ConnectionSettings>,
        cx: &'a mut VisualTestContext,
        inbox: tokio::sync::mpsc::UnboundedReceiver<Command>,
        registry: super::super::MainWindow,
    }

    fn fixture(cx: &mut TestAppContext) -> Fixture<'_> {
        cx.update(super::super::init);
        let (engine, _updates, mut inbox) = Engine::fixture(Snapshot::default());
        let registry = super::super::MainWindow::default();
        let registration = std::rc::Rc::downgrade(&registry.settings_editor);
        let slot = std::rc::Rc::new(std::cell::RefCell::new(None));
        let saved = slot.clone();
        let (_, cx) = cx.add_window_view(move |window, cx| {
            let editor = cx.new(|cx| {
                ConnectionSettings::new(
                    registration,
                    engine.commands.clone(),
                    engine.snapshot.clone(),
                    window,
                    cx,
                )
            });
            saved.replace(Some(editor.clone()));
            gpui_kit::base::Root::new(editor, window, cx)
        });
        let editor = slot.borrow().clone().unwrap();
        *registry.settings_editor.borrow_mut() = Some(editor.clone());
        while inbox.try_recv().is_ok() {}
        Fixture {
            editor,
            cx,
            inbox,
            registry,
        }
    }

    #[gpui::test]
    fn opening_library_details_and_returning_preserves_active_source(cx: &mut TestAppContext) {
        let Fixture {
            editor,
            cx,
            mut inbox,
            ..
        } = fixture(cx);
        let source = crate::library::FolderSource {
            id: "music".into(),
            name: "Music".into(),
            location: crate::library::FolderLocation::Local {
                path: "/fixture".into(),
            },
        };
        editor.update(cx, |editor, cx| {
            editor.snapshot.libraries = vec![crate::app::sources::LibraryChoice::Folder(source)];
            editor.snapshot.preferences =
                super::super::preferences::project(&crate::app::AppState::new());
            cx.notify();
        });
        for selector in ["settings-library-0", "settings-back-libraries"] {
            cx.update(|window, cx| window.draw(cx).clear(cx));
            cx.update(|window, cx| window.draw(cx).clear(cx));
            let target = cx.debug_bounds(selector).unwrap().center();
            cx.simulate_click(target, Default::default());
            cx.run_until_parked();
        }
        assert!(editor.read_with(cx, |editor, _| editor.detail_key.is_none()));
        assert!(
            !std::iter::from_fn(|| inbox.try_recv().ok()).any(|cmd| matches!(
                cmd,
                Command::LibraryOption(..) | Command::SaveConnection { .. }
            ))
        );
    }
    #[gpui::test]
    fn about_artwork_reveals_activity_on_the_fourth_click(cx: &mut TestAppContext) {
        let Fixture {
            editor,
            cx,
            mut inbox,
            ..
        } = fixture(cx);
        editor.update(cx, |editor, cx| {
            editor.snapshot.preferences =
                super::super::preferences::project(&crate::app::AppState::new());
            editor.category_index = crate::app::state::SettingsState::CATEGORY_COUNT - 1;
            editor.settings_revision += 1;
            cx.notify();
        });
        for i in 1..=4 {
            cx.update(|window, cx| window.draw(cx).clear(cx));
            cx.update(|window, cx| window.draw(cx).clear(cx));
            let logo = cx.debug_bounds("about-ansi-logo").unwrap();
            cx.simulate_click(logo.center(), Default::default());
            cx.run_until_parked();
            assert_eq!(
                editor.read_with(cx, |editor, _| editor.activity_open),
                i == 4
            );
            assert_eq!(
                std::iter::from_fn(|| inbox.try_recv().ok()).any(|cmd| matches!(
                    cmd,
                    Command::Action(crate::app::Action::Settings(
                        crate::app::action::SettingsAction::ReadActivityHistory
                    ))
                )),
                i == 4
            );
        }
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let back = cx.debug_bounds("settings-about-back").unwrap().center();
        cx.simulate_click(back, Default::default());
        cx.run_until_parked();
        assert!(!editor.read_with(cx, |editor, _| editor.activity_open));
    }
    #[gpui::test]
    fn theme_highlight_previews_without_saving_and_enter_applies(cx: &mut TestAppContext) {
        use crate::app::state::TextampSetting;
        let Fixture {
            editor,
            cx,
            mut inbox,
            ..
        } = fixture(cx);
        cx.update(|window, cx| {
            editor.update(cx, |editor, cx| {
                let state = crate::app::AppState::new();
                editor.snapshot.preferences = super::super::preferences::project(&state);
                editor.category_index = 1;
                editor.settings_revision += 1;
                editor.category_navigation = false;
                editor
                    .theme_list
                    .update(cx, |list, cx| list.focus(window, cx));
                cx.notify();
            })
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(cx.debug_bounds("theme-preview").is_some());
        while inbox.try_recv().is_ok() {}
        cx.simulate_keystrokes("down");
        cx.run_until_parked();
        let row = editor.read_with(cx, |editor, cx| {
            editor.theme_list.read(cx).selected_index().unwrap().row
        });
        assert!(
            !std::iter::from_fn(|| inbox.try_recv().ok())
                .any(|command| matches!(command, Command::Preference { .. }))
        );
        cx.simulate_keystrokes("enter");
        let expected = crate::app::theme::ThemeName::all()[row];
        assert!(std::iter::from_fn(|| inbox.try_recv().ok()).any(|command| matches!(command, Command::Preference { setting: TextampSetting::Theme(name), .. } if name == expected)));
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let target = cx.debug_bounds("theme-choice-3").unwrap().center();
        cx.simulate_click(target, Default::default());
        assert!(
            !std::iter::from_fn(|| inbox.try_recv().ok())
                .any(|command| matches!(command, Command::Preference { .. }))
        );
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.simulate_click(target, Default::default());
        let expected = crate::app::theme::ThemeName::all()[3];
        assert!(std::iter::from_fn(|| inbox.try_recv().ok()).any(|command| matches!(command, Command::Preference { setting: TextampSetting::Theme(name), .. } if name == expected)));
    }

    #[gpui::test]
    fn settings_close_cancels_the_current_connection_and_releases_registration(
        cx: &mut TestAppContext,
    ) {
        let Fixture {
            editor,
            cx,
            mut inbox,
            registry,
            ..
        } = fixture(cx);
        let initial_owner = editor.read_with(cx, |editor, _| editor.owner);
        cx.update(|window, cx| {
            editor.update(cx, |editor, cx| {
                editor.choose(None, Kind::Server, window, cx)
            })
        });
        let current_owner = editor.read_with(cx, |editor, _| editor.owner);
        assert_ne!(initial_owner, current_owner);
        while inbox.try_recv().is_ok() {}
        let weak = editor.downgrade();
        cx.update(|_, cx| {
            weak.update(cx, |editor, cx| editor.finish_close(cx))
                .unwrap()
        });
        let sent: Vec<_> = std::iter::from_fn(|| inbox.try_recv().ok()).collect();
        assert!(sent.iter().any(
            |command| matches!(command, Command::CancelConnection(owner) if *owner == current_owner)
        ));
        assert!(!sent.iter().any(
            |command| matches!(command, Command::CancelConnection(owner) if *owner == initial_owner)
        ));
        assert!(registry.settings_editor.borrow().is_none());
    }

    #[gpui::test]
    fn closing_a_transferred_editor_preserves_the_staged_connection(cx: &mut TestAppContext) {
        let Fixture {
            editor,
            cx,
            mut inbox,
            registry,
        } = fixture(cx);
        cx.update(|window, cx| {
            editor.update(cx, |editor, cx| {
                editor.choose(None, Kind::Server, window, cx);
                editor.fields[0].update(cx, |field, cx| {
                    field.set_value("http://127.0.0.1:1234", window, cx)
                });
                editor.phase = Some(Progress::Checking);
                while inbox.try_recv().is_ok() {}
                editor.handoff(window, cx).unwrap();
                editor.finish_close(cx);
            })
        });
        let Command::StageSettings(draft) = inbox.try_recv().unwrap() else {
            panic!("Expected staged Settings");
        };
        assert!(matches!(
            draft.progress,
            crate::app::settings_transfer::Progress::Checking
        ));
        let Some(crate::app::sources::dialogs::Dialog::Navidrome(form)) = draft.dialog else {
            panic!("Expected server form");
        };
        assert_eq!(form.fields[0].value.as_str(), "http://127.0.0.1:1234");
        assert!(inbox.try_recv().is_err());
        assert!(registry.settings_editor.borrow().is_none());
    }

    #[gpui::test]
    fn settings_handoff_retains_draft_and_ownership_if_the_engine_has_closed(
        cx: &mut TestAppContext,
    ) {
        let Fixture {
            editor,
            cx,
            mut inbox,
            ..
        } = fixture(cx);
        cx.update(|window, cx| {
            editor.update(cx, |editor, cx| {
                editor.choose(None, Kind::Server, window, cx);
                editor.fields[0].update(cx, |field, cx| {
                    field.set_value("http://127.0.0.1:1234", window, cx)
                });
                editor.phase = Some(Progress::Checking);
            })
        });
        inbox.close();
        cx.update(|window, cx| {
            editor.update(cx, |editor, cx| {
                assert!(editor.handoff(window, cx).is_err());
                assert!(editor.request_ownership == RequestOwnership::Editor);
                assert_eq!(
                    editor.fields[0].read(cx).value().as_str(),
                    "http://127.0.0.1:1234"
                );
            })
        });
    }
}
