use char_api::{Activity, Change, Command, Input, Kind, Result};
use char_core::{Runtime, Storage};
use char_scripted::{ID, Scripted};
use char_storage_sqlite::Sqlite;
use tempfile::TempDir;

fn open(profile: &TempDir) -> Runtime<Sqlite> {
    let mut rt = Runtime::new(Sqlite::open(&profile.path().join("char.sqlite3")).unwrap());
    rt.register(Scripted).unwrap();
    rt
}

fn message(text: &str) -> Command {
    Command::Submit(Input::Message(text.into()))
}

fn event(text: &str) -> Command {
    Command::Submit(Input::Event {
        source: "test".into(),
        key: "42".into(),
        text: text.into(),
    })
}

fn drain(rt: &mut Runtime<Sqlite>) {
    for _ in 0..100 {
        if rt.tick().unwrap().is_empty() {
            return;
        }
    }
    panic!("script did not settle");
}

#[test]
fn concurrent_sessions_stream_steer_and_stop_independently() -> Result<()> {
    let dir = TempDir::new().unwrap();
    let mut rt = open(&dir);
    let a = rt.create(ID, "A")?.id;
    let b = rt.create(ID, "B")?.id;
    let first = rt.dispatch(a, message("slow"))?;
    rt.dispatch(b, message("slow"))?;
    let progress = rt.tick()?;
    assert_eq!(progress.len(), 2);
    assert_eq!(progress[0].revision, first.revision + 1);
    assert!(matches!(progress[0].change, Change::Delta(_)));
    rt.dispatch(a, Command::Steer("shorter".into()))?;
    rt.dispatch(b, Command::Stop)?;
    let stopped = rt.history(b, None, 10)?;
    drain(&mut rt);
    assert_eq!(rt.history(b, None, 10)?, stopped);
    assert_eq!(stopped.last().unwrap().text, "Stopped");
    let tail = rt.history(a, None, 2)?;
    assert_eq!(tail[0].kind, Kind::Steering);
    assert!(tail[1].text.contains("shorter"));
    let prev = rt.history(a, Some(tail[0].id), 2)?;
    assert_eq!(prev[0].text, "slow");
    assert_eq!(prev[1].text, "Thi");
    assert_eq!(rt.session(a)?.activity, Activity::Idle);
    Ok(())
}

#[test]
fn approvals_pause_until_one_decision_or_stop() -> Result<()> {
    let dir = TempDir::new().unwrap();
    let mut rt = open(&dir);
    let id = rt.create(ID, "Requests")?.id;
    for allowed in [false, true] {
        rt.dispatch(id, message("permission"))?;
        assert!(rt.dispatch(id, Command::Decide(true)).is_err());
        assert!(matches!(
            rt.tick()?[0].change,
            Change::Added(Kind::Approval, _)
        ));
        assert_eq!(rt.session(id)?.activity, Activity::AwaitingApproval);
        assert!(rt.tick()?.is_empty());
        assert!(rt.dispatch(id, message("other")).is_err());
        rt.dispatch(id, Command::Decide(allowed))?;
        assert!(rt.dispatch(id, Command::Decide(allowed)).is_err());
        drain(&mut rt);
        assert_eq!(
            rt.history(id, None, 1)?[0].text,
            if allowed {
                "Simulated read complete."
            } else {
                "Read skipped."
            }
        );
    }
    rt.dispatch(id, message("permission"))?;
    rt.tick()?;
    rt.dispatch(id, Command::Stop)?;
    assert!(rt.dispatch(id, Command::Decide(true)).is_err());
    Ok(())
}

#[test]
fn external_event_keeps_draft_and_restarts_from_checkpoint() -> Result<()> {
    let dir = TempDir::new().unwrap();
    let mut rt = open(&dir);
    let id = rt.create(ID, "CI")?.id;
    rt.dispatch(id, Command::SaveDraft("unsent 🦀".into()))?;
    rt.dispatch(id, event("build"))?;
    assert_eq!(rt.dispatch(id, event("build"))?.change, Change::Duplicate);
    drain(&mut rt);
    drop(rt);

    let mut rt = open(&dir);
    assert_eq!(rt.draft(id)?, "unsent 🦀");
    assert_eq!(rt.dispatch(id, event("build"))?.change, Change::Duplicate);
    assert!(rt.dispatch(id, event("changed")).is_err());
    let other = rt.create(ID, "Other")?.id;
    assert!(rt.dispatch(other, event("build")).is_err());
    assert!(rt.history(other, None, 10)?.is_empty());
    rt.dispatch(id, message("unsent 🦀"))?;
    drain(&mut rt);
    assert!(rt.draft(id)?.is_empty());
    let history = rt.history(id, None, 10)?;
    assert_eq!(history.len(), 4);
    assert_eq!(history[0].kind, Kind::Event);
    assert_eq!(history[3].text, "Reply 2 · You said “unsent 🦀”");
    Ok(())
}

#[test]
fn crash_recovery_never_replays_pending_requests_or_partial_answers() -> Result<()> {
    let dir = TempDir::new().unwrap();
    let mut rt = open(&dir);
    let a = rt.create(ID, "Streaming")?.id;
    let b = rt.create(ID, "Waiting")?.id;
    rt.dispatch(a, event("slow"))?;
    rt.dispatch(b, message("permission"))?;
    rt.tick()?;
    assert!(Sqlite::open(&dir.path().join("char.sqlite3")).is_err());
    assert_eq!(rt.session(a)?.activity, Activity::Running);
    drop(rt);
    for _ in 0..2 {
        let mut next = open(&dir);
        assert_eq!(next.session(b)?.activity, Activity::Interrupted);
        assert!(next.dispatch(b, Command::Decide(true)).is_err());
        assert_eq!(next.dispatch(a, event("slow"))?.change, Change::Duplicate);
        assert!(next.tick()?.is_empty());
        let history = next.history(a, None, 10)?;
        assert_eq!(history.len(), 3);
        assert_eq!(history[1].text, "Thi");
        assert!(history[2].text.contains("Interrupted"));
    }
    Ok(())
}

#[test]
fn missing_harness_leaves_history_and_drafts_accessible() -> Result<()> {
    let dir = TempDir::new().unwrap();
    let mut rt = open(&dir);
    assert!(rt.register(Scripted).is_err());
    assert!(rt.capabilities(ID)?.steering);
    let id = rt.create(ID, "Local")?.id;
    rt.dispatch(id, message("test"))?;
    drain(&mut rt);
    drop(rt);
    let store = Sqlite::open(&dir.path().join("char.sqlite3"))?;
    assert_eq!(store.archive(id)?.unwrap().format, "scripted/count-v1");
    let mut missing = Runtime::new(store);
    missing.dispatch(id, Command::SaveDraft("keep".into()))?;
    assert!(missing.dispatch(id, message("attempt")).is_err());
    assert_eq!(missing.draft(id)?, "keep");
    assert_eq!(missing.history(id, None, 20)?.len(), 2);
    Ok(())
}

#[test]
fn tool_calls_and_adjacent_agent_messages_keep_their_turn_on_replay() -> Result<()> {
    use char_api::{ToolAction, ToolPhase};
    let dir = TempDir::new().unwrap();
    let mut rt = open(&dir);
    let id = rt.create(ID, "Activity")?.id;
    let first = rt.dispatch(id, message("tools"))?.revision;
    let change = rt.tick()?.remove(0).change;
    assert!(matches!(change,Change::Tool(ref t) if t.phase==ToolPhase::Running));
    drain(&mut rt);
    let second = rt.dispatch(id, message("messages"))?.revision;
    drain(&mut rt);
    drop(rt);
    let reloaded = open(&dir);
    let page = reloaded.history(id, None, 3)?;
    assert_eq!(
        page.iter().map(|i| i.text.as_str()).collect::<Vec<_>>(),
        ["messages", "First note", "Second note"]
    );
    assert!(page.iter().all(|i| i.info.turn == Some(second)));
    let previous = reloaded.history(id, Some(page[0].id), 10)?;
    assert_eq!(previous.len(), 6);
    assert!(
        previous
            .iter()
            .all(|i| i.info.turn == Some(first) && i.info.created_ms > 0)
    );
    let read = previous[2].info.tool.as_ref().unwrap();
    assert_eq!(read.phase, ToolPhase::Completed);
    assert_eq!(
        read.call_id,
        previous[1].info.tool.as_ref().unwrap().call_id
    );
    assert_eq!(read.duration_ms, Some(25));
    assert!(matches!(
        read.action,
        ToolAction::Command { read: true, .. }
    ));
    assert_eq!(read.output.as_deref(), Some("Simulated output"));
    let old: char_api::Item =
        serde_json::from_str(r#"{"id":1,"kind":"Tool","text":"legacy"}"#).unwrap();
    assert_eq!(old.info, Default::default());
    Ok(())
}
