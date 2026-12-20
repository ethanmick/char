use super::*;
use char_api::{Activity, Session, client::Catalog};
use char_client::routes::Routes;
use rune::{Env, Runtime};
use std::sync::mpsc;

fn session_data(preview: &str) -> Session {
    Session {
        updated_ms: 0,
        id: 1,
        title: "New chat".into(),
        workspace: Some("/project".into()),
        preview: Some(preview.into()),
        harness: "test".into(),
        setup: Default::default(),
        activity: Activity::Idle,
        revision: 1,
        guard: Default::default(),
    }
}

fn window(session: Session) -> Window {
    let mut routes = Routes::default();
    routes.embedded = true;
    let runtime = routes.local;
    routes.names.push((runtime, "Local".into()));
    let catalog = Catalog {
        views: vec![],
        runtime,
        default_harness: session.harness.clone(),
        can_choose_harness: false,
        harnesses: [(
            session.harness.clone(),
            char_api::Capabilities {
                streaming: true,
                steering: true,
                cancellation: true,
                approvals: true,
                resume: true,
            },
        )]
        .into(),
        workspaces: vec![],
        sessions: vec![session],
    };
    Window {
        chat: Chat::attach(routes, catalog, None),
        ..Default::default()
    }
}

fn mount_sidebar(w: &mut Window, nodes: impl IntoIterator<Item = Widget>) {
    let nodes = nodes.into_iter().map(|kind| Component {
        kind,
        style: Style::default(),
    });
    let ops = (1..)
        .zip(nodes)
        .flat_map(|(id, node)| {
            [
                Op::Create { id, node },
                Op::Insert {
                    parent: id - 1,
                    id,
                    index: None,
                },
            ]
        })
        .collect();
    assert!(w.sidebar.apply(Batch {
        shortcuts: vec![],
        generation: 1,
        mount: true,
        accepted: mpsc::channel().0,
        ops,
    }));
}

#[test]
fn late_composer_respects_a_click_in_search_after_open() {
    use char_api::client::{Page, Snapshot};
    for search in [false, true] {
        let session = session_data("New chat");
        let mut w = window(session.clone());
        let id = w.chat.threads[0].id;
        w.chat.selected = Some(id);
        mount_sidebar(&mut w, [Widget::Sidebar, Widget::SearchInput]);
        // Hold the composer empty while the replacement editor is loading.
        w.regions.insert(
            "Composer",
            View {
                generation: 1,
                ..Default::default()
            },
        );
        let mut rt = Runtime::new(w, view::render, (1100., 760.), Env::new(true, 1.));
        rt.frame(0.);
        rt.update(|w, tx| {
            w.receive(
                Event::Open(
                    id,
                    Snapshot {
                        session,
                        page: Page {
                            items: vec![],
                            older: false,
                        },
                        draft: String::new(),
                        worktree: None,
                    },
                ),
                tx,
            );
        });
        rt.frame(0.016);
        if search {
            rt.click("search");
            rt.frame(0.016);
        }
        rt.update(|w, _| {
            w.regions.remove("Composer");
        });
        rt.frame(0.016);
        rt.update(|w, _| {
            assert_eq!(w.search.focused, search);
            assert_eq!(w.input.focused, !search);
        });
    }
}

#[test]
fn background_preview_refreshes_through_cached_containers_without_worker_traffic() {
    let mut w = window(session_data("Draft · original"));
    let id = w.chat.threads[0].id;
    let (tx, rx) = mpsc::channel();
    w.sidebar.sender = Some(tx);
    w.sidebar.sync(&w.chat, "", true, None);
    let Message::Update(initial) = rx.recv().unwrap() else {
        panic!()
    };
    assert_eq!(initial["upsert"][0]["title"], "Draft");
    assert!(!initial.to_string().contains("original"));
    mount_sidebar(
        &mut w,
        [
            Widget::Sidebar,
            Widget::ScrollView { row_height: None },
            Widget::Box { direction: None },
            Widget::Pressable {
                command: Some(Command::Select),
                target: Some(id.to_string()),
                label: None,
                active: false,
                disabled: false,
            },
            Widget::Text {
                target: Some(id.to_string()),
                text: "Draft".into(),
                size: None,
                weight: None,
                color: None,
            },
        ],
    );
    let mut rt = Runtime::new(w, view::render, (1100., 760.), Env::new(true, 1.));
    rt.frame(0.);
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.label.as_deref() == Some("Draft · original"))
    );
    rt.update(|w, tx| {
        let mut session = session_data("Draft · revised");
        session.revision += 1;
        w.receive(
            Event::Changed(id.runtime, session, Some(Change::DraftSaved), None),
            tx,
        );
    });
    rt.frame(0.016);
    assert!(rx.try_recv().is_err());
    let elements = rt.elements();
    assert!(
        elements
            .iter()
            .any(|e| e.label.as_deref() == Some("Draft · revised"))
    );
    assert!(
        elements
            .iter()
            .any(|e| e.text.as_deref() == Some("Draft · revised"))
    );
}

#[test]
fn cleanup_failure_updates_the_notice_without_appending_a_transcript_item() {
    let mut w = window(session_data("Existing chat"));
    let id = w.chat.threads[0].id;
    w.chat.selected = Some(id);
    w.chat.items.push(char_api::Item {
        info: Default::default(),
        id: 1,
        kind: Kind::User,
        text: "Existing chat".into(),
    });
    let mut rt = Runtime::new(w, view::render, (1100., 760.), Env::new(true, 1.));
    rt.frame(0.);
    for message in ["First cleanup failed", "Second cleanup failed"] {
        rt.update(|w, tx| {
            let mut session = w.chat.current().unwrap().session.clone();
            session.setup.archived = true;
            session.revision += 1;
            let error = Failure::new("test.cleanup", message, "fixture");
            w.receive(
                Event::Changed(
                    id.runtime,
                    session,
                    Some(Change::CleanupFailed(error)),
                    None,
                ),
                tx,
            );
            assert_eq!(w.chat.items.len(), 1);
        });
        rt.frame(0.016);
        assert!(
            rt.elements()
                .iter()
                .any(|e| e.text.as_deref() == Some(message))
        );
    }
}

#[test]
fn escape_leaves_details_in_other_panes_open() {
    let mut w = window(session_data("Primary"));
    w.chat.selected = Some(w.chat.threads[0].id);
    let mut secondary = window(session_data("Secondary"));
    let id = secondary.chat.threads[0].id;
    let key = format!("input-{id}");
    secondary.chat.selected = Some(id);
    secondary.chat.global = Some(Failure::new("test.secondary", "Secondary error", "test"));
    secondary.details = true;
    w.panes.insert(key.clone(), secondary);
    let mut rt = Runtime::new(w, view::render, (1100., 760.), Env::new(true, 1.));
    rt.update(|w, tx| {
        // An idle primary has nothing to dismiss in the other pane.
        assert!(!w.key(&Key::Escape.into(), tx));
        assert!(w.panes[&key].details);
        w.chat.global = Some(Failure::new("test.primary", "Primary error", "test"));
        w.details = true;
        w.last_editor = Some(id.to_string());
        assert!(w.key(&Key::Escape.into(), tx));
        assert!(w.details);
        assert!(!w.panes[&key].details);
        // A subsequent Stop in the same editor also leaves the primary alone.
        assert!(w.key(&Key::Escape.into(), tx));
        assert!(w.details);
    });
}

#[test]
fn reopening_a_bound_pane_resets_disclosures_when_previews_replace_details() {
    use char_api::client::{Page, SessionRef, Snapshot, Uuid};
    use char_client::directory::{Connector, Host};
    struct Offline;
    impl Connector for Offline {
        fn connect(&self, _: &Host) -> char_api::Result<char_client::Client> {
            unreachable!("the test supplies events directly")
        }
    }
    let runtime = Uuid::new_v4();
    let session = session_data("Bound pane");
    let id = SessionRef {
        runtime,
        session: session.id,
    };
    let mut pane = Window {
        pane_id: "bound".into(),
        ..Default::default()
    };
    let _driver = pane.chat.add_host(
        Host {
            runtime,
            name: "Test".into(),
            connector: "test".into(),
            destination: String::new(),
            executable: String::new(),
            profile: None,
        },
        std::sync::Arc::new(Offline),
    );
    pane.chat.selected = Some(id);
    pane.disclosures
        .expanded
        .insert(format!("{id}/tool-1-read"));
    pane.apply_chat_event(Event::Connected(Catalog {
        runtime,
        views: vec![],
        default_harness: session.harness.clone(),
        can_choose_harness: false,
        harnesses: Default::default(),
        workspaces: vec![],
        sessions: vec![session.clone()],
    }));
    pane.apply_chat_event(Event::Open(
        id,
        Snapshot {
            session,
            draft: "reconnected".into(),
            page: Page {
                items: vec![],
                older: false,
            },
            worktree: None,
        },
    ));
    assert_eq!(pane.chat.draft, "reconnected");
    assert!(pane.disclosures.expanded.is_empty());
    assert_eq!(pane.disclosures.revision, 1);
}

#[test]
fn draft_receipts_preserve_the_workspace_projection_until_the_public_title_changes() {
    let mut w = window(session_data("Draft · first"));
    let id = w.chat.threads[0].id;
    w.chat.selected = Some(id);
    let mut rt = Runtime::new(w, view::render, (1100., 760.), Env::new(true, 1.));
    rt.frame(0.);
    rt.update(|w, tx| {
        let initial = w.view_revision.get();
        assert!(!w.receive(Event::Saved(id, 2, "second".into()), tx));
        assert_eq!(w.view_revision.get(), initial);
        let mut session = session_data("Draft · second");
        session.revision = 2;
        session.guard.draft = 2;
        w.receive(
            Event::Changed(
                id.runtime,
                session.clone(),
                Some(Change::DraftSaved),
                Some("second".into()),
            ),
            tx,
        );
        assert_eq!(w.input.text.as_str(), "second");
        assert_eq!(w.chat.current().unwrap().session.guard.draft, 2);
        assert_eq!(w.view_revision.get(), initial);

        session.preview = None;
        session.revision = 3;
        session.guard.draft = 3;
        w.receive(
            Event::Changed(
                id.runtime,
                session,
                Some(Change::DraftSaved),
                Some(String::new()),
            ),
            tx,
        );
        assert!(w.input.text.is_empty());
        assert_eq!(w.view_revision.get(), initial + 1);
    });
}

// Leave the driver unstarted so requests remain in flight until the test
// explicitly delivers a reply.
fn picker_window() -> (Window, char_chat::Driver) {
    use char_client::directory::{Connector, Host};
    struct Unstarted;
    impl Connector for Unstarted {
        fn connect(&self, _: &Host) -> Result<char_client::Client> {
            unreachable!()
        }
    }
    let mut w = window(session_data("Draft"));
    let runtime = char_api::client::Uuid::new_v4();
    let driver = w.chat.add_host(
        Host {
            name: "Mini".into(),
            runtime,
            connector: "test".into(),
            destination: String::new(),
            executable: String::new(),
            profile: None,
        },
        std::sync::Arc::new(Unstarted),
    );
    w.chat.apply(Event::Connected(Catalog {
        views: vec![],
        runtime,
        default_harness: "test".into(),
        can_choose_harness: false,
        harnesses: Default::default(),
        workspaces: vec![char_api::client::Workspace {
            id: char_api::client::WorkspaceRef {
                runtime,
                workspace: char_api::client::Uuid::new_v4(),
            },
            path: "/project".into(),
        }],
        sessions: vec![session_data("Remote chat")],
    }));
    w.chat.selected = Some(w.chat.threads.last().unwrap().id);
    w.chat.folder = "/project".into();
    (w, driver)
}

#[test]
fn busy_new_chat_and_saved_folder_can_be_retried() {
    let (w, _driver) = picker_window();
    let mut rt = Runtime::new(w, view::render, (1100., 760.), Env::new(true, 1.));
    rt.update(|w, tx| {
        w.new_chat(tx);
        assert!(w.chat.loading());
        w.new_chat(tx);
        assert_eq!(w.chat.error().unwrap().site, "chat.open.busy");
        w.folder(tx);
        assert!(w.chat.error().is_none());
    });
    rt.frame(0.);
    rt.click("workspace-0");
    rt.frame(0.4);
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.key.as_deref() == Some("details-choice"))
    );
    rt.update(|w, tx| {
        let id = w.chat.selected.unwrap();
        let s = w.chat.current().unwrap().session.clone();
        w.receive(
            Event::Open(
                id,
                char_api::client::Snapshot {
                    session: s,
                    page: char_api::client::Page {
                        items: vec![],
                        older: false,
                    },
                    draft: String::new(),
                    worktree: None,
                },
            ),
            tx,
        );
        assert!(!w.chat.loading());
        assert!(w.picker.is_some());
    });
    rt.frame(0.4);
    rt.click("back-choice");
    rt.frame(0.4);
    rt.click("workspace-0");
    rt.update(|w, _| {
        assert!(w.picker.is_none());
        assert!(w.chat.loading());
    });
}

#[test]
fn pending_command_preserves_browsed_directory_and_path_focus() {
    let (mut w, _driver) = picker_window();
    let id = w.chat.selected.unwrap();
    w.chat.archive();
    assert!(w.chat.pending());
    w.picker = Some(picker::Picker::Browse {
        runtime: id.runtime,
        path: Box::new(TextEdit::new("/remote")),
        error: None,
        details: false,
    });
    w.chat.browsing = Some((
        id.runtime,
        char_api::client::Folders {
            path: "/remote".into(),
            children: vec![],
        },
    ));
    let mut rt = Runtime::new(w, view::render, (580., 440.), Env::new(true, 1.));
    rt.frame(0.);
    rt.click("choose");
    rt.frame(0.4);
    rt.click("back-choice");
    rt.frame(0.4);
    rt.click("remote-path");
    rt.frame(0.1);
    rt.update(|w, tx| {
        let mut session = w.chat.current().unwrap().session.clone();
        session.revision += 1;
        w.receive(Event::Accepted(id, session.revision), tx);
        w.receive(
            Event::Changed(id.runtime, session, Some(Change::SetupChanged), None),
            tx,
        );
        assert!(!w.chat.pending());
        assert_eq!(
            w.chat.browsing.as_ref().unwrap().1.path.to_str(),
            Some("/remote")
        );
    });
    rt.frame(0.1);
    rt.update(|_, tx| assert_eq!(tx.focused(), Some("remote-path")));
    rt.key(Key::Text("X".into()).into());
    rt.frame(0.016);
    rt.update(|w, _| {
        let Some(picker::Picker::Browse { path, .. }) = &w.picker else {
            panic!("lost picker")
        };
        assert!(path.text.as_str().contains('X'));
        assert!(w.chat.draft.is_empty());
    });
}

#[test]
fn back_from_busy_notice_restores_the_latest_remote_listing_or_error() {
    for failed in [false, true] {
        let (mut w, _driver) = picker_window();
        let id = w.chat.selected.unwrap();
        w.chat.archive();
        w.picker = Some(picker::Picker::Browse {
            runtime: id.runtime,
            path: Box::new(TextEdit::new("/before")),
            error: None,
            details: false,
        });
        let mut rt = Runtime::new(w, view::render, (580., 440.), Env::new(true, 1.));
        rt.update(|w, tx| {
            w.new_chat(tx);
            if failed {
                w.chat.global = Some(Failure::new(
                    "test.browse",
                    "Try another folder.",
                    "list failed",
                ));
            } else {
                w.chat.browsing = Some((
                    id.runtime,
                    char_api::client::Folders {
                        path: "/after".into(),
                        children: vec![],
                    },
                ));
            }
            w.browse_complete(failed);
        });
        rt.frame(0.);
        rt.click("back-choice");
        rt.frame(0.4);
        rt.update(|w, _| {
            let Some(picker::Picker::Browse { path, error, .. }) = &w.picker else {
                panic!("lost browser");
            };
            assert!(w.chat.global.is_none());
            if failed {
                assert_eq!(error.as_ref().unwrap().site, "test.browse");
                assert_eq!(path.text.as_str(), "/before");
            } else {
                assert!(error.is_none());
                assert_eq!(path.text.as_str(), "/after");
            }
        });
    }
}

#[test]
fn failed_directory_click_shows_the_error_and_retries_the_requested_path() {
    for (row, target) in [("up", "/home"), ("dir-0", "/home/user/src")] {
        let (mut w, driver) = picker_window();
        let runtime = w.chat.selected.unwrap().runtime;
        // Simulate a route shutting down before its offline notice arrives.
        drop(driver);
        w.picker = Some(picker::Picker::Browse {
            runtime,
            path: Box::new(TextEdit::new("/home/user")),
            error: None,
            details: false,
        });
        w.chat.browsing = Some((
            runtime,
            char_api::client::Folders {
                path: "/home/user".into(),
                children: vec!["src".into()],
            },
        ));
        let mut rt = Runtime::new(w, view::render, (580., 440.), Env::new(true, 1.));
        rt.frame(0.);
        rt.click(row);
        rt.frame(0.4);
        rt.update(|w, _| {
            let Some(picker::Picker::Browse { path, error, .. }) = &w.picker else {
                panic!("lost browser");
            };
            assert!(w.chat.global.is_none());
            assert_eq!(error.as_ref().unwrap().site, "client.queue");
            assert_eq!(path.text.as_str(), target);
        });
        assert!(
            !rt.elements()
                .iter()
                .any(|e| e.key.as_deref() == Some("choose"))
        );
        rt.click("details-folder");
        rt.frame(0.4);
        rt.click("go");
        rt.frame(0.4);
        assert!(
            rt.elements()
                .iter()
                .any(|e| e.key.as_deref() == Some("details-folder"))
        );
    }
}

#[test]
fn folder_popover_tracks_a_cached_custom_trigger_and_survives_its_removal() {
    let mut w = window(session_data("Existing chat"));
    w.sidebar.name = "Sidebar";
    mount_folder_trigger(&mut w);
    let mut rt = Runtime::new(w, view::render, (1100., 760.), Env::new(true, 1.));
    rt.frame(0.);
    rt.click("Sidebar-3");
    rt.frame(0.4);
    let elements = rt.elements();
    let trigger = elements
        .iter()
        .find(|e| e.key.as_deref() == Some("Sidebar-3"))
        .unwrap();
    let popup = elements
        .iter()
        .find(|e| e.key.as_deref() == Some("folder-picker"))
        .unwrap();
    assert_eq!(trigger.expanded, Some(true));
    assert!((popup.rect[0] - trigger.rect[0]).abs() < 1.);
    assert!((popup.rect[1] - trigger.rect[1] - trigger.rect[3] - 6.).abs() < 1.);
    let before = popup.rect;
    rt.update(|w, _| mount_sidebar(w, [Widget::Sidebar, Widget::SearchInput]));
    rt.frame(0.4);
    rt.frame(0.4);
    let popup = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("folder-picker"))
        .unwrap();
    assert_eq!(popup.rect, before);
}

fn folder_button() -> Widget {
    Widget::Pressable {
        command: Some(Command::Folder),
        target: None,
        label: Some("Choose folder".into()),
        active: false,
        disabled: false,
    }
}

fn mount_folder_trigger(w: &mut Window) {
    mount_sidebar(
        w,
        [
            Widget::Sidebar,
            Widget::Box { direction: None },
            folder_button(),
            Widget::Text {
                text: "Choose folder".into(),
                target: None,
                size: None,
                weight: None,
                color: None,
            },
        ],
    );
}

#[test]
fn shortcut_adopts_a_late_trigger_and_navigation_keeps_its_position() {
    let (mut w, _driver) = picker_window();
    w.sidebar.name = "Sidebar";
    let mut rt = Runtime::new(w, view::render, (1100., 760.), Env::new(true, 1.));
    rt.frame(0.);
    rt.update(|w, tx| assert!(w.key(&Key::Command('o').into(), tx)));
    rt.frame(0.4);
    rt.update(|w, _| mount_folder_trigger(w));
    rt.frame(0.4);
    rt.frame(0.4);
    let elements = rt.elements();
    let trigger = elements
        .iter()
        .find(|e| e.key.as_deref() == Some("Sidebar-3"))
        .unwrap();
    assert_eq!(trigger.expanded, Some(true));
    let x = trigger.rect[0];
    let y = trigger.rect[1] + trigger.rect[3] + 6.;
    rt.update(|w, _| mount_sidebar(w, [Widget::Sidebar, Widget::SearchInput]));
    rt.frame(0.4);
    for key in ["switch-runtime", "runtime-1", "browse", "back-folders"] {
        rt.click(key);
        rt.frame(0.4);
        let popup = rt
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("folder-picker"))
            .unwrap();
        assert!((popup.rect[0] - x).abs() < 1., "{key}: {:?}", popup.rect);
        assert!((popup.rect[1] - y).abs() < 1., "{key}: {:?}", popup.rect);
    }
}

#[test]
fn only_keyboard_opens_follow_a_late_composer_trigger() {
    for clicked in [false, true] {
        let mut w = window(session_data("Chat"));
        w.sidebar.name = "Sidebar";
        mount_folder_trigger(&mut w);
        let mut rt = Runtime::new(w, view::render, (1100., 760.), Env::new(true, 1.));
        rt.frame(0.);
        if clicked {
            rt.click("Sidebar-3");
        } else {
            rt.update(|w, tx| assert!(w.key(&Key::Command('o').into(), tx)));
        }
        rt.frame(0.4);
        rt.update(|w, _| {
            mount_composer_button(w, "folder", folder_button());
        });
        rt.frame(0.4);
        rt.frame(0.4);
        let elements = rt.elements();
        let el = |key| {
            elements
                .iter()
                .find(|e| e.key.as_deref() == Some(key))
                .unwrap()
        };
        assert_eq!(el("Sidebar-3").expanded, Some(clicked));
        assert_eq!(el("folder").expanded, Some(!clicked));
        let owner = if clicked { "Sidebar-3" } else { "folder" };
        assert!((el("folder-picker").rect[0] - el(owner).rect[0]).abs() < 1.);
    }
}

#[test]
fn closing_the_picker_waits_for_the_editor_or_restore_control() {
    for archived in [false, true] {
        let mut session = session_data("Chat");
        session.setup.archived = archived;
        let mut w = window(session);
        w.chat.selected = Some(w.chat.threads[0].id);
        w.regions.insert(
            "Composer",
            View {
                name: "Composer",
                generation: 1,
                ..Default::default()
            },
        );
        let mut rt = Runtime::new(w, view::render, (1100., 760.), Env::new(true, 1.));
        rt.frame(0.);
        rt.update(|w, tx| w.folder(tx));
        rt.frame(0.1);
        rt.key(Key::Escape.into());
        rt.frame(0.1);
        rt.update(|w, _| {
            assert!(w.picker.is_none());
            if !archived {
                w.regions.remove("Composer");
                return;
            }
            mount_composer_button(
                w,
                "restore",
                Widget::Pressable {
                    command: Some(Command::Restore),
                    target: None,
                    label: Some("Restore chat".into()),
                    active: false,
                    disabled: false,
                },
            );
        });
        rt.frame(0.1);
        rt.update(|_, tx| {
            assert_eq!(
                tx.focused(),
                Some(if archived { "restore" } else { "input" })
            )
        });
    }
}

fn mount_composer_button(w: &mut Window, control: &str, kind: Widget) {
    let mut composer = View {
        name: "Composer",
        ..Default::default()
    };
    let mut trigger = Component {
        kind,
        style: Style::default(),
    };
    trigger.style.control = Some(control.into());
    assert!(composer.apply(Batch {
        shortcuts: vec![],
        generation: 1,
        mount: true,
        accepted: mpsc::channel().0,
        ops: vec![
            Op::Create {
                id: 1,
                node: Component {
                    kind: Widget::Region,
                    style: Style::default()
                }
            },
            Op::Insert {
                parent: 0,
                id: 1,
                index: None
            },
            Op::Create {
                id: 2,
                node: trigger
            },
            Op::Insert {
                parent: 1,
                id: 2,
                index: None
            },
        ],
    }));
    w.regions.insert("Composer", composer);
}

#[test]
fn accepted_folder_choice_does_not_focus_the_previous_action() {
    for archived in [true, false] {
        let (mut w, _driver) = picker_window();
        if archived {
            w.chat.threads.last_mut().unwrap().session.setup.archived = true;
        } else {
            w.chat.selected = None;
        }
        let old = if archived {
            "restore"
        } else {
            "pick-workspace"
        };
        let mut button = folder_button();
        if let Widget::Pressable { command, .. } = &mut button {
            *command = Some(if archived {
                Command::Restore
            } else {
                Command::New
            });
        }
        mount_composer_button(&mut w, old, button);
        let mut rt = Runtime::new(w, view::render, (1100., 760.), Env::new(true, 1.));
        rt.frame(0.);
        rt.update(|_, tx| tx.focus(old, false));
        rt.frame(0.1);
        rt.update(|w, tx| {
            assert_eq!(tx.focused(), Some(old));
            w.folder(tx);
        });
        rt.frame(0.4);
        if !archived {
            rt.click("runtime-1");
            rt.frame(0.4);
        }
        rt.click("workspace-0");
        rt.frame(0.4);
        rt.update(|w, tx| {
            assert!(w.picker.is_none());
            assert_ne!(tx.focused(), Some(old));
        });
    }
}

#[test]
fn failed_remote_open_returns_to_the_draft_unless_search_has_focus() {
    for search in [false, true] {
        let (mut w, _driver) = picker_window();
        let remote = w.chat.selected.unwrap().runtime;
        let original = w.chat.threads[0].id;
        w.chat.selected = Some(original);
        w.chat.draft = "Keep me".into();
        w.input = TextEdit::new(w.chat.draft.clone());
        w.picker = Some(picker::Picker::Folders(remote));
        let mut rt = Runtime::new(w, view::render, (1100., 760.), Env::new(true, 1.));
        rt.frame(0.);
        rt.click("workspace-0");
        rt.frame(0.1);
        if search {
            rt.click("search");
            rt.frame(0.1);
        }
        rt.update(|w, tx| {
            w.receive(
                Event::OpenError(
                    remote,
                    Failure::new("test.open", "Choose another folder.", "folder removed"),
                ),
                tx,
            );
            assert_eq!(w.chat.selected, Some(original));
            assert_eq!(w.chat.draft, "Keep me");
        });
        rt.frame(0.1);
        rt.update(|_, tx| assert_eq!(tx.focused(), Some(if search { "search" } else { "input" })));
    }
}

#[test]
fn local_dialog_omits_empty_start_path_and_keeps_rejected_choices_retryable() {
    let mut w = window(session_data("Chat"));
    w.chat.selected = Some(w.chat.threads[0].id);
    let mut rt = Runtime::new(w, view::render, (1100., 760.), Env::new(true, 1.));
    rt.update(|w, tx| w.folder(tx));
    rt.frame(0.);
    rt.click("browse");
    rt.frame(0.1);
    assert!(rt.file_dialog().unwrap().1.directory.is_none());
    // This fixture has no live sender, so the request fails immediately.
    rt.resolve_file_dialog(Some("/project".into())).unwrap();
    rt.frame(0.4);
    rt.click("back-choice");
    rt.frame(0.4);
    rt.click("browse");
    rt.frame(0.1);
    rt.resolve_file_dialog(None).unwrap();
    rt.frame(0.1);
    rt.update(|w, tx| {
        assert!(w.picker.is_none());
        assert_eq!(tx.focused(), Some("input"));
    });
}

#[test]
fn customization_never_falls_back_to_folder_selection() {
    let mut w = window(session_data("Chat"));
    w.customizing = true;
    let mut rt = Runtime::new(w, view::render, (480., 620.), Env::new(true, 1.));
    rt.update(|w, tx| {
        w.new_chat(tx);
        assert!(w.picker.is_none());
        w.chat.selected = Some(w.chat.threads[0].id);
        w.chat.hosts[0].online = false;
        w.new_chat(tx);
        assert!(w.picker.is_none());
    });
}

#[test]
fn sidebar_shortcut_dismisses_the_picker_and_refocuses_the_editor() {
    for width in [580., 1100.] {
        let mut w = window(session_data("Chat"));
        w.chat.selected = Some(w.chat.threads[0].id);
        let mut rt = Runtime::new(w, view::render, (width, 760.), Env::new(true, 1.));
        rt.frame(0.);
        rt.update(|w, tx| w.folder(tx));
        rt.frame(0.1);
        rt.update(|w, tx| assert!(w.key(&Key::Command('b').into(), tx)));
        rt.frame(0.1);
        rt.update(|w, tx| {
            assert!(w.picker.is_none());
            assert_eq!(w.drawer, width == 580.);
            assert_eq!(w.hidden, width == 1100.);
            assert_eq!(tx.focused(), Some("input"));
        });
        rt.key(Key::Text("visible".into()).into());
        rt.frame(0.1);
        rt.update(|w, _| {
            assert_eq!(w.input.text.as_str(), "visible");
            assert!(!w.drawer);
        });
    }
}
