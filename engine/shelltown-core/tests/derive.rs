//! Truth rule (brief, section 5; PROTOCOL.md, "What sets the state").
use serde_json::Value;
use shelltown_core::derive::{signal_from_hook, Facts, Signal, Timing, TurnEvidence, WaitKind};
use shelltown_core::protocol::{SessionState as S, StateSource as Src};
use shelltown_core::sessionfile::ProcStatus;
use std::path::PathBuf;

const T: Timing = Timing {
    done_hold_ms: 8_000,
    break_after_ms: 90_000,
};

fn proc(status: ProcStatus) -> Signal {
    Signal::Proc {
        status: Some(status),
        waiting_for: None,
    }
}
fn waiting(what: &str) -> Signal {
    Signal::Proc {
        status: Some(ProcStatus::Waiting),
        waiting_for: Some(what.to_string()),
    }
}
fn tool(id: &str) -> Signal {
    Signal::ToolOpened {
        source: Src::Transcript,
        id: id.to_string(),
        name: "Bash".into(),
        started_at: 0,
        summary: None,
        tool_use_id: Some(id.to_string()),
    }
}
fn tool_end(id: &str) -> Signal {
    Signal::ToolClosed {
        source: Src::Transcript,
        id: id.to_string(),
    }
}
fn turn_end() -> Signal {
    Signal::TurnEnded {
        source: Src::Transcript,
        evidence: TurnEvidence::EndTurn,
    }
}

/// Replays a series of signals, one per second, and returns the state at the end.
fn replay(signals: Vec<Signal>) -> (Facts, u64) {
    let mut f = Facts::new();
    let mut at = 1_000_000;
    for s in &signals {
        f.apply(s, at);
        at += 1_000;
    }
    (f, at)
}

#[test]
fn no_signal_at_all_is_unknown_with_a_reason() {
    let f = Facts::new();
    let d = f.derive(1_000, &T);
    assert_eq!(d.state, S::Unknown);
    assert_eq!(d.source, Src::None);
    assert_eq!(d.reason.unwrap().code, "state.no_signal");
}

#[test]
fn busy_is_working_and_an_open_tool_makes_it_tool() {
    let (f, at) = replay(vec![proc(ProcStatus::Busy)]);
    let d = f.derive(at, &T);
    assert_eq!((d.state, d.source), (S::Working, Src::Process));
    let (f, at) = replay(vec![proc(ProcStatus::Busy), tool("t1")]);
    let d = f.derive(at, &T);
    assert_eq!((d.state, d.source), (S::Tool, Src::Transcript));
    let (f, at) = replay(vec![proc(ProcStatus::Busy), tool("t1"), tool_end("t1")]);
    assert_eq!(f.derive(at, &T).state, S::Working);
}

#[test]
fn parallel_tools_keep_the_state_until_the_last_one_closes() {
    let (f, at) = replay(vec![
        proc(ProcStatus::Busy),
        tool("a"),
        tool("b"),
        tool_end("a"),
    ]);
    assert_eq!(f.derive(at, &T).state, S::Tool);
    assert_eq!(f.current_tool().unwrap().id, "b");
}

#[test]
fn waiting_status_has_priority_over_everything_and_says_what_it_waits_for() {
    let (f, at) = replay(vec![
        proc(ProcStatus::Busy),
        tool("t"),
        waiting("permission prompt"),
    ]);
    let d = f.derive(at, &T);
    assert_eq!((d.state, d.source), (S::WaitingPermission, Src::Process));
    assert_eq!(f.wait_kind(), Some(WaitKind::Permission));

    let (f, at) = replay(vec![proc(ProcStatus::Busy), waiting("input needed")]);
    assert_eq!(f.derive(at, &T).state, S::WaitingAnswer);
    assert_eq!(f.wait_kind(), Some(WaitKind::Question));

    // Reply at the terminal: the status leaves `waiting`, the tool resumes.
    let (f, at) = replay(vec![
        proc(ProcStatus::Busy),
        tool("t"),
        waiting("permission prompt"),
        proc(ProcStatus::Busy),
    ]);
    assert_eq!(f.derive(at, &T).state, S::Tool);
    assert_eq!(f.wait_kind(), None);
}

#[test]
fn a_request_during_a_break_raises_the_hand_at_once() {
    let (mut f, at) = replay(vec![proc(ProcStatus::Busy), proc(ProcStatus::Idle)]);
    let later = at + 200_000;
    assert_eq!(f.derive(later, &T).state, S::Break);
    f.apply(&waiting("permission prompt"), later);
    assert_eq!(f.derive(later, &T).state, S::WaitingPermission);
}

#[test]
fn turn_end_confirmed_by_idle_is_done_then_idle_then_break() {
    let mut f = Facts::new();
    f.apply(&proc(ProcStatus::Busy), 1_000);
    f.apply(&turn_end(), 2_000);
    // `Stop` is not reliable alone: as long as the process says it is busy, it is working.
    assert_eq!(f.derive(2_000, &T).state, S::Working);
    f.apply(&proc(ProcStatus::Idle), 2_050);
    assert_eq!(f.derive(2_050, &T).state, S::Done);
    assert_eq!(f.derive(2_050 + 7_999, &T).state, S::Done);
    assert_eq!(f.derive(2_050 + 8_000, &T).state, S::Idle);
    assert_eq!(f.derive(2_050 + 89_999, &T).state, S::Idle);
    assert_eq!(f.derive(2_050 + 90_000, &T).state, S::Break);
}

#[test]
fn idle_without_end_evidence_is_idle_not_done() {
    // "No" at the terminal: no `Stop`, hence no celebration.
    let (f, at) = replay(vec![proc(ProcStatus::Busy), proc(ProcStatus::Idle)]);
    let d = f.derive(at, &T);
    assert_eq!((d.state, d.source), (S::Idle, Src::Process));
}

#[test]
fn interrupted_turn_is_idle_not_error_nor_done() {
    let (f, at) = replay(vec![
        proc(ProcStatus::Busy),
        Signal::Interrupted {
            source: Src::Transcript,
        },
        proc(ProcStatus::Idle),
    ]);
    assert_eq!(f.derive(at, &T).state, S::Idle);
}

#[test]
fn old_turn_evidence_does_not_leak_into_the_next_turn() {
    let (f, at) = replay(vec![
        proc(ProcStatus::Busy),
        turn_end(),
        proc(ProcStatus::Idle),
        proc(ProcStatus::Busy),
        proc(ProcStatus::Idle),
    ]);
    assert_eq!(
        f.derive(at, &T).state,
        S::Idle,
        "the second turn showed no end"
    );
}

#[test]
fn api_error_is_error_with_reason_until_the_next_turn() {
    let (f, at) = replay(vec![
        proc(ProcStatus::Busy),
        Signal::ApiError {
            source: Src::Transcript,
        },
        proc(ProcStatus::Idle),
    ]);
    let d = f.derive(at, &T);
    assert_eq!(d.state, S::Error);
    assert_eq!(d.reason.unwrap().code, "state.api_error");
    assert_eq!(
        f.derive(at + 500_000, &T).state,
        S::Error,
        "the error does not go to pause on its own"
    );
    let (f, at) = replay(vec![
        proc(ProcStatus::Busy),
        Signal::ApiError {
            source: Src::Transcript,
        },
        proc(ProcStatus::Idle),
        proc(ProcStatus::Busy),
    ]);
    assert_eq!(f.derive(at, &T).state, S::Working);
}

#[test]
fn absent_pid_after_idle_is_not_finished() {
    // An idle session loses its process after about an hour: it stays paused.
    let (mut f, at) = replay(vec![proc(ProcStatus::Busy), proc(ProcStatus::Idle)]);
    f.apply(&Signal::ProcessGone { clean_exit: false }, at);
    assert_eq!(f.process_alive(), Some(false));
    assert_eq!(f.derive(at, &T).state, S::Idle);
    assert_eq!(f.derive(at + 200_000, &T).state, S::Break);
}

#[test]
fn process_lost_while_active_is_unknown_never_invented() {
    for active in [
        vec![proc(ProcStatus::Busy)],
        vec![proc(ProcStatus::Busy), tool("t")],
        vec![proc(ProcStatus::Busy), waiting("permission prompt")],
    ] {
        let (mut f, at) = replay(active);
        f.apply(&Signal::ProcessGone { clean_exit: false }, at);
        let d = f.derive(at, &T);
        assert_eq!(d.state, S::Unknown);
        assert_eq!(d.source, Src::Process);
        assert_eq!(d.reason.unwrap().code, "state.process_lost");
        assert!(f.current_tool().is_none(), "no tool invented");
    }
}

#[test]
fn clean_exit_is_stopped() {
    let (mut f, at) = replay(vec![proc(ProcStatus::Busy), proc(ProcStatus::Idle)]);
    f.apply(&Signal::ProcessGone { clean_exit: true }, at);
    let d = f.derive(at, &T);
    assert_eq!((d.state, d.source), (S::Stopped, Src::Process));
}

#[test]
fn state_from_the_agent_list_is_not_trusted_as_activity() {
    // `state: working` comes out of a model: `status: idle` is authoritative.
    let mut f = Facts::new();
    f.apply(
        &Signal::AgentList {
            has_process: true,
            status: Some(ProcStatus::Idle),
            waiting_for: None,
            source_state: Some("working".into()),
        },
        1_000,
    );
    let d = f.derive(1_000, &T);
    assert_eq!(d.state, S::Idle);
    // `state: done` without a process proves nothing either: the session is not finished for all that.
    let mut f = Facts::new();
    f.apply(&proc(ProcStatus::Idle), 1_000);
    f.apply(
        &Signal::AgentList {
            has_process: false,
            status: None,
            waiting_for: None,
            source_state: Some("done".into()),
        },
        2_000,
    );
    assert_eq!(f.derive(2_000, &T).state, S::Idle);
    assert_eq!(f.process_alive(), Some(false));
    // Without a process, and without any other signal, `working` does not become an invented activity.
    let mut f = Facts::new();
    f.apply(
        &Signal::AgentList {
            has_process: false,
            status: None,
            waiting_for: None,
            source_state: Some("working".into()),
        },
        2_000,
    );
    assert_ne!(f.derive(2_000, &T).state, S::Working);
}

#[test]
fn stopped_without_process_in_the_agent_list_is_stopped() {
    let mut f = Facts::new();
    f.apply(
        &Signal::AgentList {
            has_process: false,
            status: None,
            waiting_for: None,
            source_state: Some("stopped".into()),
        },
        1_000,
    );
    let d = f.derive(1_000, &T);
    assert_eq!((d.state, d.source), (S::Stopped, Src::AgentList));
    // `stopped` with a live process: the process wins.
    let mut f = Facts::new();
    f.apply(
        &Signal::AgentList {
            has_process: true,
            status: Some(ProcStatus::Busy),
            waiting_for: None,
            source_state: Some("stopped".into()),
        },
        1_000,
    );
    assert_eq!(f.derive(1_000, &T).state, S::Working);
}

#[test]
fn session_restarts_after_stopped_when_signals_come_back() {
    let (mut f, at) = replay(vec![
        proc(ProcStatus::Idle),
        Signal::ProcessGone { clean_exit: true },
    ]);
    assert_eq!(f.derive(at, &T).state, S::Stopped);
    f.apply(&proc(ProcStatus::Busy), at);
    assert_eq!(
        f.derive(at, &T).state,
        S::Working,
        "`claude --resume` restarts the same session"
    );
}

#[test]
fn transcript_alone_gives_a_state_when_no_process_status_exists() {
    let mut f = Facts::new();
    f.apply(
        &Signal::TurnStarted {
            source: Src::Transcript,
        },
        1_000,
    );
    let d = f.derive(1_000, &T);
    assert_eq!((d.state, d.source), (S::Working, Src::Transcript));
    f.apply(&tool("t"), 1_100);
    assert_eq!(f.derive(1_100, &T).state, S::Tool);
    f.apply(&tool_end("t"), 1_200);
    f.apply(&turn_end(), 1_300);
    assert_eq!(f.derive(1_300, &T).state, S::Done);
}

#[test]
fn transcript_signal_does_not_contradict_a_process_that_says_idle() {
    // A late transcript line must not resurrect an activity.
    let (mut f, at) = replay(vec![proc(ProcStatus::Busy), proc(ProcStatus::Idle)]);
    f.apply(&tool("vieux"), at);
    assert_eq!(f.derive(at, &T).state, S::Idle);
}

#[test]
fn restored_session_keeps_calm_states_and_reconfirms_active_ones() {
    // After an engine restart: what was calm stays so, what was active is not invented.
    for (prior, want) in [
        (S::Idle, S::Idle),
        (S::Done, S::Idle),
        (S::Stopped, S::Stopped),
    ] {
        let f = Facts::restored(prior, 1_000, Src::Process, Some(1_000));
        assert_eq!(f.derive(9_500, &T).state, want, "{prior:?}");
    }
    assert_eq!(
        Facts::restored(S::Break, 1_000, Src::Process, None)
            .derive(200_000, &T)
            .state,
        S::Break
    );
    for prior in [
        S::Working,
        S::Tool,
        S::WaitingPermission,
        S::WaitingAnswer,
        S::Unknown,
    ] {
        let d = Facts::restored(prior, 1_000, Src::Process, None).derive(2_000, &T);
        assert_eq!(d.state, S::Unknown, "{prior:?}");
        assert_eq!(d.reason.unwrap().code, "state.engine_restarted");
    }
    // Without a process after the restart: still unknown, with the reason for the loss.
    let mut gone = Facts::restored(S::Working, 1_000, Src::Process, None);
    gone.apply(&Signal::ProcessGone { clean_exit: false }, 2_000);
    let d = gone.derive(2_000, &T);
    assert_eq!(d.state, S::Unknown);
    assert_eq!(d.reason.unwrap().code, "state.process_lost");
    // The first real signal clears the reserve.
    let mut f = Facts::restored(S::Working, 1_000, Src::Process, None);
    f.apply(&proc(ProcStatus::Busy), 3_000);
    assert_eq!(f.derive(3_000, &T).state, S::Working);
}

#[test]
fn history_only_session_is_at_rest_and_says_why() {
    let d = Facts::history_only(Some(5)).derive(10, &T);
    assert_eq!(d.state, S::Break);
    assert_eq!(d.reason.unwrap().code, "state.history_only");
}

#[test]
fn deadlines_say_when_to_look_again() {
    let mut f = Facts::new();
    f.apply(&proc(ProcStatus::Busy), 1_000);
    assert_eq!(
        f.next_deadline(1_000, &T),
        None,
        "nothing to wait for during work"
    );
    f.apply(&turn_end(), 2_000);
    f.apply(&proc(ProcStatus::Idle), 2_000);
    assert_eq!(f.next_deadline(2_000, &T), Some(10_000), "end of `done`");
    assert_eq!(f.next_deadline(10_000, &T), Some(92_000), "start of pause");
    assert_eq!(f.next_deadline(92_000, &T), None);
}

// --- Real hooks ----------------------------------------------------------------------------------

fn hook_fixture(rel: &str) -> Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../fixtures/hooks")
        .join(rel);
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn hook(rel: &str) -> Signal {
    signal_from_hook(&hook_fixture(rel), 0).unwrap_or_else(|| panic!("{rel} not understood"))
}

#[test]
fn hooks_drive_the_state_like_the_protocol_table_says() {
    let mut f = Facts::new();
    let mut at = 1_000;
    let mut step = |f: &mut Facts, rel: &str, want: S| {
        f.apply(&hook(rel), at);
        assert_eq!(f.derive(at, &T).state, want, "after {rel}");
        at += 1_000;
    };
    step(&mut f, "print/session-start.json", S::Idle);
    step(&mut f, "print/user-prompt-submit.json", S::Working);
    step(&mut f, "print/pre-tool-use.json", S::Tool);
    // The permission request comes from the decision channel, not from an observing hook.
    let asked = Signal::PermissionAsked {
        source: Src::Hook,
        question: false,
    };
    f.apply(&asked, 3_100);
    assert_eq!(f.derive(3_100, &T).state, S::WaitingPermission);
    step(&mut f, "print/post-tool-use.json", S::Working);
    // The failure carries the tool_use_id of its own command: that one is opened.
    let failure = hook_fixture("print/post-tool-use-failure.json");
    let mut opened = hook_fixture("print/pre-tool-use.json");
    opened["tool_use_id"] = failure["tool_use_id"].clone();
    f.apply(&signal_from_hook(&opened, 0).unwrap(), 4_500);
    assert_eq!(f.derive(4_500, &T).state, S::Tool);
    step(&mut f, "print/post-tool-use-failure.json", S::Working);
    step(&mut f, "print/stop.json", S::Done);
    step(&mut f, "print/session-end.json", S::Stopped);
}

#[test]
fn a_question_waits_for_an_answer_not_a_permission() {
    let mut f = Facts::new();
    f.apply(&Signal::TurnStarted { source: Src::Hook }, 1_000);
    let asked = Signal::PermissionAsked {
        source: Src::Hook,
        question: true,
    };
    f.apply(&asked, 1_100);
    let d = f.derive(1_100, &T);
    assert_eq!((d.state, d.source), (S::WaitingAnswer, Src::Hook));
}

#[test]
fn clearing_is_not_an_end() {
    // `/clear` gives SessionEnd with reason clear, then SessionStart: the session continues.
    let mut payload = hook_fixture("interactive/session-end.json");
    payload["reason"] = "clear".into();
    let h = signal_from_hook(&payload, 0).unwrap();
    let mut f = Facts::new();
    f.apply(&proc(ProcStatus::Idle), 500);
    f.apply(&h, 1_000);
    assert_ne!(f.derive(1_000, &T).state, S::Stopped);
}

#[test]
fn subagent_hooks_are_recognized_and_do_not_make_the_session_look_busy() {
    let start = hook("print/subagent-start.json");
    let mut f = Facts::new();
    f.apply(&proc(ProcStatus::Idle), 500);
    f.apply(&start, 1_000);
    assert_eq!(f.derive(1_000, &T).state, S::Idle);
    // A sub-agent's tool does not change the main character's state.
    let mut payload = hook_fixture("print/pre-tool-use.json");
    payload["agent_id"] = "a7350bb7f8f3cb431".into();
    let h = signal_from_hook(&payload, 0).unwrap();
    f.apply(&h, 1_100);
    assert_eq!(f.derive(1_100, &T).state, S::Idle);
}

#[test]
fn hook_payload_garbage_gives_nothing_and_never_a_path() {
    for bad in [
        serde_json::json!(null),
        serde_json::json!([]),
        serde_json::json!({"hook_event_name": 12}),
        serde_json::json!({"hook_event_name": "Stop", "session_id": "../../x"}),
    ] {
        assert!(signal_from_hook(&bad, 0).is_none(), "{bad}");
    }
    let mut unknown = hook_fixture("print/stop.json");
    unknown["hook_event_name"] = "FutureEvent".into();
    assert!(signal_from_hook(&unknown, 0).is_none());
    // `transcript_path` is never taken over: the path is rebuilt from the root and the UUID.
    let h = hook("print/stop.json");
    assert!(!format!("{h:?}").contains(".jsonl"));
}

#[test]
fn a_session_stopped_with_the_app_says_so_and_lets_a_new_signal_bring_it_back() {
    // The app closed while Shelltown was driving it: stopped, with the reason and the next step.
    for (resumable, code) in [
        (true, "state.interrupted_resume"),
        (false, "state.interrupted"),
    ] {
        let mut f = Facts::restored(S::Working, 1_000, Src::Process, None);
        assert!(f.restored_as_active());
        f.apply(&Signal::StoppedWithApp { resumable }, 2_000);
        let d = f.derive(3_000, &T);
        assert_eq!(d.state, S::Stopped);
        assert_eq!(d.reason.unwrap().code, code);
        // The process is confirmed gone: a late "process gone" from the orphan sweep changes nothing.
        f.apply(&Signal::ProcessGone { clean_exit: false }, 3_000);
        assert_eq!(f.derive(3_100, &T).reason.unwrap().code, code);
    }
    // Resumed: the first signal of the new process erases the stop and its reason.
    let mut f = Facts::restored(S::Tool, 1_000, Src::Process, None);
    f.apply(&Signal::StoppedWithApp { resumable: true }, 2_000);
    f.apply(&Signal::SessionStarted { source: Src::Hook }, 4_000);
    f.apply(&Signal::TurnStarted { source: Src::Hook }, 4_100);
    let d = f.derive(4_200, &T);
    assert_eq!(d.state, S::Working);
    assert!(d.reason.is_none());
    // A session that ends by itself afterwards is plainly stopped.
    f.apply(&Signal::ProcessGone { clean_exit: true }, 5_000);
    let d = f.derive(5_100, &T);
    assert_eq!(d.state, S::Stopped);
    assert!(d.reason.is_none());
    // After a second restart the reason is read back from the database; a session not stopped keeps nothing.
    let mut again = Facts::restored(S::Stopped, 2_000, Src::Process, None);
    again.remember_stopped_with_app(true);
    assert_eq!(
        again.derive(9_000, &T).reason.unwrap().code,
        "state.interrupted_resume"
    );
    let mut idle = Facts::restored(S::Idle, 2_000, Src::Process, None);
    idle.remember_stopped_with_app(true);
    assert_eq!(idle.derive(2_500, &T).state, S::Idle);
    assert!(!idle.restored_as_active());
}

#[test]
fn a_sleep_time_jump_does_not_turn_working_or_freshly_idle_into_dead_work() {
    let mut active = Facts::new();
    active.apply(&Signal::SessionStarted { source: Src::Hook }, 1_000);
    active.apply(&Signal::TurnStarted { source: Src::Hook }, 2_000);
    let gap = 8 * 60 * 60 * 1_000;
    active.pause_elapsed(gap);
    assert_eq!(active.derive(gap + 3_000, &T).state, S::Working);
    active.apply(&turn_end(), gap + 4_000);
    assert_eq!(active.derive(gap + 4_001, &T).state, S::Done);
    let mut idle = Facts::new();
    idle.apply(&proc(ProcStatus::Idle), 1_000);
    idle.pause_elapsed(gap);
    assert_eq!(idle.derive(gap + 2_000, &T).state, S::Idle);
    assert_eq!(idle.derive(gap + 92_000, &T).state, S::Break);
}

#[test]
fn at_rest_since_the_cli_says_so_not_since_shelltown_looked() {
    // Shelltown starts (or restarts) an hour after the agent's last turn: the status carries when it came to rest, and the agent is on
    // its break at once rather than back at its desk as if its turn had just ended.
    let hour_ago = 1_000_000;
    let now = hour_ago + 3_600_000;
    // First sight, the status written an hour ago.
    let mut f = Facts::new();
    f.apply(&proc(ProcStatus::Idle), hour_ago);
    assert_eq!(f.derive(now, &T).state, S::Break);
    // First sight at once (a new session's first signals), the CLI's own time just after: the earlier time wins.
    let mut f = Facts::new();
    f.apply(&proc(ProcStatus::Idle), now);
    f.apply(&proc(ProcStatus::Idle), hour_ago);
    assert_eq!(f.derive(now, &T).state, S::Break);
    // After a restart, what the CLI says replaces what the database kept.
    let mut f = Facts::restored(S::Idle, now - 1_000, Src::Process, Some(now - 1_000));
    f.apply(&proc(ProcStatus::Idle), hour_ago);
    assert_eq!(f.derive(now, &T).state, S::Break);
    assert_eq!(f.last_signal_at(), Some(now - 1_000), "never back in time");
    // A turn in between: the rest starts again when it ends, whatever an older status says afterwards.
    let mut f = Facts::new();
    f.apply(&proc(ProcStatus::Idle), hour_ago);
    f.apply(&proc(ProcStatus::Busy), now - 10_000);
    f.apply(&proc(ProcStatus::Idle), now - 5_000);
    assert_eq!(f.derive(now, &T).state, S::Idle);
}
