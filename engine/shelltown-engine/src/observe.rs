//! What the hook of Shelltown reports about the sessions it sees (`SessionStart`, `UserPromptSubmit`, tools, `Stop`), and the
//! summaries of permission requests for web clients (no decision is possible from them).
use crate::engine::{Audience, Engine};
use crate::util::now_ms;
use serde_json::Value;
use shelltown_core::derive::Signal;
use shelltown_core::label::{Label, LocalText};
use shelltown_core::neutralize::neutralize_line;
use shelltown_core::protocol::*;

impl Engine {
    pub(crate) fn on_observe(&mut self, event: &str, payload: &Value) {
        let Some(uuid) = payload.get("session_id").and_then(Value::as_str) else {
            return;
        };
        let Some(sid) = self.local.by_provider.get(uuid).cloned() else {
            return;
        };
        self.rawlog_hook(&sid, event, payload);
        let now = now_ms();
        if event == "UserPromptSubmit" {
            if let Some(prompt) = payload.get("prompt").and_then(Value::as_str) {
                // The evidence that a message Shelltown pasted into a hosted CLI was delivered (decision 0030).
                self.hosted_user_text_seen(&sid, prompt, None);
            }
        }
        // What one of its subagents does is the subagent's: its start and its end are its own rows.
        let subagent = payload
            .get("agent_id")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(|s| neutralize_line(s, 120));
        if let Some(agent) = subagent {
            match event {
                "SubagentStop" => {
                    if let Some(row) = self
                        .sessions
                        .get_mut(&sid)
                        .and_then(|e| e.session.subagents.iter_mut().find(|s| s.id == agent))
                    {
                        crate::local::end_if_at_work(row, SubagentState::Done, now);
                    }
                    return self.refresh_session(&sid);
                }
                // Its card and its transcript are on disk from now on: it gets its row at once.
                "SubagentStart" => return self.scan_subagents(&sid, uuid),
                _ => {}
            }
        }
        let signal = match shelltown_core::derive::signal_from_hook(payload, now) {
            Some(Signal::Nothing) | None => return,
            Some(signal) => signal,
        };
        if let Some(entry) = self.sessions.get_mut(&sid) {
            entry.facts.apply(&signal, now);
        }
        self.refresh_session(&sid);
        if matches!(signal, Signal::TurnEnded { .. }) {
            // The hook carries the reply itself: the transcript may not have it yet.
            let reply = payload
                .get("last_assistant_message")
                .and_then(Value::as_str)
                .map(str::to_string);
            self.turn_over(&sid, crate::turns::TurnEnd::Ok, reply);
        }
    }

    /// Summary of a request for web clients: no decision is possible from them.
    pub(crate) fn on_notice(&mut self, notice: crate::decisions::Notice) {
        use crate::decisions::Notice;
        match notice {
            Notice::Requested {
                id,
                session_uuid,
                tool,
                requested_at,
                expires_at,
                in_terminal,
            } => {
                let Some(sid) = self.local.by_provider.get(&session_uuid).cloned() else {
                    return;
                };
                let class = shelltown_core::tools::classify_tool(&tool);
                let summary = PermissionSummary {
                    id: id.clone(),
                    session_id: sid.clone(),
                    subagent_id: None,
                    state: PermissionState::Pending,
                    tool_name: neutralize_line(&tool, 120),
                    tool_label: LocalText::tool(&tool),
                    icon: class.icon,
                    mcp_server: class.mcp_server,
                    summary: String::new(),
                    risk: PermissionSummaryRisk::UnknownShape,
                    decidable: Capability {
                        allowed: false,
                        modes: Vec::new(),
                        reason: Some(Label::new(if in_terminal {
                            "cap.approve.codex_terminal"
                        } else {
                            "cap.approve.surface"
                        })),
                    },
                    requested_at,
                    expires_at,
                    resolved_at: None,
                    resolved_by: None,
                };
                self.permissions.insert(id, summary.clone());
                self.emit(
                    "permission.requested",
                    Audience::All,
                    None,
                    &PermissionRequestedEvent {
                        permission: summary,
                    },
                );
                self.refresh_session(&sid);
            }
            Notice::Resolved {
                id,
                state,
                resolved_by,
            } => {
                let Some(mut summary) = self.permissions.remove(&id) else {
                    return;
                };
                summary.state = state;
                summary.resolved_at = Some(now_ms());
                summary.resolved_by =
                    serde_json::from_value(Value::String(resolved_by.to_string())).ok();
                let sid = summary.session_id.clone();
                self.emit(
                    "permission.resolved",
                    Audience::All,
                    None,
                    &PermissionResolvedEvent {
                        permission: summary,
                    },
                );
                self.refresh_session(&sid);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::args::Options;
    use crate::decisions::Notice;
    use serde_json::json;
    use shelltown_core::derive::Facts;
    use shelltown_core::sessionfile::EntryKind;

    const UUID: &str = "06e96aee-9c02-4528-8ad5-f8fea6e1f6ff";

    /// An engine with no source of its own, holding one session of `UUID`, in `facts`.
    fn engine_with_session(facts: Facts) -> Engine {
        let mut e = Engine::new(Options::for_unit_tests()).unwrap();
        let now = now_ms();
        let session = e.base_session(
            "ses_perm",
            UUID,
            EntryKind::Interactive,
            None,
            None,
            now,
            now,
        );
        e.sessions.insert(
            "ses_perm".into(),
            crate::engine::SessionEntry {
                session,
                facts,
                last_sent: serde_json::Map::new(),
                provider_id: Some(UUID.to_string()),
                title_is_custom: false,
                demo: false,
                dirty: false,
                cwd: None,
                todos: vec![],
                listed_in_agents: false,
                stopped_at: None,
                lost_at: None,
                driver_alive: true,
                ended_with_app: false,
            },
        );
        e.local
            .by_provider
            .insert(UUID.to_string(), "ses_perm".to_string());
        e
    }

    #[test]
    fn a_subagents_tools_and_end_are_its_own() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let _entered = runtime.enter();
        let mut facts = Facts::new();
        facts.apply(
            &Signal::TurnStarted {
                source: StateSource::Hook,
            },
            now_ms(),
        );
        let mut e = engine_with_session(facts);
        e.sessions.get_mut("ses_perm").unwrap().session.subagents = vec![Subagent {
            id: "a1".into(),
            type_: Some("Explore".into()),
            description: None,
            state: SubagentState::Running,
            background: true,
            started_at: now_ms(),
            ended_at: None,
            current_tool: None,
            appearance_seed: 7,
        }];
        // The subagent reads a file: its agent does not.
        e.on_observe(
            "PreToolUse",
            &json!({"session_id": UUID, "hook_event_name": "PreToolUse", "agent_id": "a1", "tool_name": "Read", "tool_use_id": "toolu_s1"}),
        );
        assert!(e.sessions["ses_perm"].session.current_tool.is_none());
        // Its end, said by the hook, is its own.
        e.on_observe(
            "SubagentStop",
            &json!({"session_id": UUID, "hook_event_name": "SubagentStop", "agent_id": "a1"}),
        );
        let row = &e.sessions["ses_perm"].session.subagents[0];
        assert_eq!(row.state, SubagentState::Done);
        assert!(row.ended_at.is_some());
    }

    #[test]
    fn the_request_open_on_the_notch_is_named_in_the_sessions_wait_until_it_is_settled() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let _entered = runtime.enter();
        let now = now_ms();
        let mut facts = Facts::new();
        facts.apply(
            &Signal::PermissionAsked {
                source: StateSource::Hook,
                question: false,
            },
            now,
        );
        let mut e = engine_with_session(facts);
        let id = format!("prm_{}", "a".repeat(32));
        e.on_notice(Notice::Requested {
            id: id.clone(),
            session_uuid: UUID.to_string(),
            tool: "Bash".to_string(),
            requested_at: now,
            expires_at: Some(now + 60_000),
            in_terminal: false,
        });
        let waiting = e.sessions["ses_perm"].session.waiting.clone().unwrap();
        assert_eq!(waiting.kind, SessionWaitingKind::Permission);
        assert_eq!(waiting.permission_id.as_deref(), Some(id.as_str()));
        e.on_notice(Notice::Resolved {
            id,
            state: PermissionState::Allowed,
            resolved_by: "notch",
        });
        let waiting = e.sessions["ses_perm"].session.waiting.clone();
        assert!(
            waiting.as_ref().is_none_or(|w| w.permission_id.is_none()),
            "{waiting:?}"
        );
    }
}
