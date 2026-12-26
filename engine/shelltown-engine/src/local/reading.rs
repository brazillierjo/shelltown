//! Reading a transcript: slices read from its cursor, its lines turned into messages (stored, then sent to the session's
//! subscribers), the cursor kept. Shelltown's own notices take their place among those lines, and after `/clear` the
//! conversation goes on in a new transcript.
use super::{system_notice, StoreLookup, Tail, SLICE_BYTES};
use crate::engine::{Audience, Engine};
use crate::util::{log, now_ms};
use shelltown_core::derive::{OpenTool, Signal};
use shelltown_core::fingerprint::sha256_hex;
use shelltown_core::protocol::*;
use shelltown_core::transcript::{AggConfig, AggState, Aggregator, Batch, ReadOutcome};
use shelltown_store::Cursor;
use std::os::unix::fs::MetadataExt;

/// Slices read at most when a notice waits for the rest of a transcript.
const NOTE_DRAIN_SLICES: usize = 64;

impl Engine {
    /// Reads the rest of a transcript, at most `budget` bytes.
    pub(super) fn pump_tail(&mut self, key: &str, budget: usize) {
        let Some(mut tail) = self.local.tails.remove(key) else {
            return;
        };
        let now = now_ms();
        // File replaced or truncated: we restart from zero, cleanly, without duplicates.
        if let Ok(meta) = tail.file.metadata() {
            let replaced = tail
                .reader
                .identity()
                .is_some_and(|i| i != (meta.dev(), meta.ino()))
                || meta.len() < tail.reader.consumed();
            if replaced {
                if tail.subagent.is_none() {
                    if let Err(e) = self.store.delete_messages(&tail.session_id) {
                        log("store.delete_messages", &e.to_string());
                    }
                }
                let cfg = AggConfig {
                    session_id: tail.session_id.clone(),
                    provider_session: tail.uuid.clone(),
                    subagent_id: tail.subagent.clone(),
                    project_root: self
                        .sessions
                        .get(&tail.session_id)
                        .and_then(|e| e.session.project_id.as_ref())
                        .and_then(|p| self.projects.get(p))
                        .and_then(|p| p.root.clone()),
                    home: self.o.home.clone(),
                    keep_content: !self.o.count_only,
                };
                tail.agg = Aggregator::new(cfg, AggState::default());
                tail.seen_size = 0;
            }
            if meta.len() > tail.seen_size {
                self.stats.bytes_appended += meta.len() - tail.seen_size;
                tail.seen_size = meta.len();
            }
        }
        let outcome = {
            let agg = &mut tail.agg;
            let reader = &mut tail.reader;
            let file = &tail.file;
            let mut lookup = StoreLookup(&self.store);
            reader.read_some(file, budget.min(16 * 1024 * 1024), &mut |line: &[u8]| {
                agg.ingest(line, &mut lookup, now);
            })
        };
        let batch = tail.agg.finish_batch();
        let outcome = match outcome {
            Ok(o) => o,
            Err(e) => {
                log("transcript.read", &e.to_string());
                ReadOutcome::CaughtUp
            }
        };
        let more = outcome == ReadOutcome::More;
        self.apply_batch(&mut tail, batch, now);
        let became_live = !tail.live && !more;
        if became_live {
            tail.live = true;
            self.on_caught_up(&tail);
        }
        let key_owned = tail.key.clone();
        self.local.tails.insert(key_owned.clone(), tail);
        if more && !self.local.backlog.contains(&key_owned) {
            self.local.backlog.push_back(key_owned);
        }
    }

    /// A transcript read to its end for the first time: the tools still open in it are the session's tools now.
    fn on_caught_up(&mut self, tail: &Tail) {
        if tail.subagent.is_some() {
            return;
        }
        let tools: Vec<OpenTool> = tail
            .agg
            .state()
            .open_tools
            .iter()
            .map(|(id, t)| OpenTool {
                id: id.clone(),
                name: t.name.clone(),
                started_at: t.started_at,
                summary: t.summary.clone(),
                tool_use_id: Some(id.clone()),
                source: StateSource::Transcript,
            })
            .collect();
        let session_id = tail.session_id.clone();
        for tool in &tools {
            self.tool_active(&session_id, &tool.name, true);
        }
        let now = now_ms();
        if let Some(entry) = self.sessions.get_mut(&session_id) {
            entry.facts.apply(
                &Signal::ToolsSnapshot {
                    source: StateSource::Transcript,
                    tools,
                },
                now,
            );
        }
        self.refresh_session(&session_id);
    }

    /// What a slice yielded: counted, its messages stored then sent, its events applied, and the session's record (its
    /// application, title, counts) brought up to date.
    fn apply_batch(&mut self, tail: &mut Tail, batch: Batch, now: u64) {
        let read_total = tail.reader.stats.bytes_read;
        self.stats.bytes_read += read_total - tail.counted_read;
        tail.counted_read = read_total;
        self.stats.lines_parsed += batch.lines_parsed;
        self.stats.lines_ignored += batch.lines_ignored;
        self.stats.lines_broken += batch.lines_broken;
        self.stats.full_rereads = self.stats.full_rereads.max(tail.reader.stats.full_rereads);
        self.stats.longest_line = self.stats.longest_line.max(tail.reader.stats.longest_line);

        let mut messages = batch.messages;
        let keep = !self.o.count_only;
        if !messages.is_empty() {
            for m in &mut messages {
                m.rev = self.next_seq();
                if m.role == MessageRole::Human {
                    if let Some(text) = m.blocks.iter().find_map(|b| match b {
                        Block::TextBlock(t) => Some(t.text.clone()),
                        _ => None,
                    }) {
                        self.pending_evidence(&tail.session_id, &text, Some(m.created_at));
                    }
                }
                if m.role == MessageRole::Human
                    && m.origin == MessageOrigin::Terminal
                    && self.hosted_has(&tail.session_id)
                {
                    // What Shelltown pasted into a hosted CLI is the person's message from Shelltown; the user line is also
                    // the evidence that it was delivered.
                    let text = m.blocks.iter().find_map(|b| match b {
                        Block::TextBlock(t) => Some(t.text.clone()),
                        _ => None,
                    });
                    if text.is_some_and(|t| {
                        self.hosted_user_text_seen(&tail.session_id, &t, Some(m.created_at))
                    }) {
                        m.origin = MessageOrigin::Shelltown;
                        m.delivery = Some(Delivery::Started);
                    }
                }
            }
        }
        let cursor = tail_cursor(tail, now);
        let errors = self.store.batch(|s| {
            let mut errors = 0;
            for m in &mut messages {
                if s.put_message(m).is_err() {
                    errors += 1;
                }
            }
            if keep && s.cursor_put(&cursor).is_err() {
                errors += 1;
            }
            errors
        });
        if errors > 0 {
            log("store.batch", &errors.to_string());
        }
        for m in messages {
            let seq = m.rev;
            self.emit_message(&tail.session_id.clone(), m, seq);
        }
        let live = tail.live;
        let session_id = tail.session_id.clone();
        let uuid = tail.uuid.clone();
        let subagent = tail.subagent.clone();
        let mut touched = false;
        for event in batch.events {
            touched |=
                self.on_transcript_event(&session_id, &uuid, subagent.as_deref(), event, live, now);
        }
        if subagent.is_none() {
            let state = tail.agg.state();
            if let Some(entry) = self.sessions.get_mut(&session_id) {
                // Where the conversation began, from the transcript; it stays after Shelltown takes the session over.
                let app = state.entrypoint.as_deref().map(app_of_entrypoint);
                if app.is_some() && entry.session.provider.app != app {
                    entry.session.provider.app = app;
                    touched = true;
                }
                if entry.session.title.is_none() && !entry.title_is_custom && keep {
                    if let Some(title) =
                        shelltown_core::desktop::fallback_title(None, state.first_prompt.as_deref())
                    {
                        entry.session.title = Some(title);
                        touched = true;
                    }
                }
                if entry.session.stats.messages != state.messages
                    || entry.session.stats.turns != Some(state.turns)
                {
                    entry.session.stats.messages = state.messages;
                    entry.session.stats.turns = Some(state.turns);
                    touched = true;
                }
            }
        }
        if touched {
            self.refresh_session(&session_id);
        }
    }

    /// Message created or modified: only to the session's subscribers. It is not kept in memory for resume, the database has it.
    pub fn emit_message(&mut self, session_id: &str, message: Message, seq: u64) {
        self.rawlog_message(session_id, &message);
        let data = MessageUpsertedEvent {
            session_id: session_id.to_string(),
            message,
        };
        self.emit_seq(
            seq,
            "message.upserted",
            Audience::Subscribers(session_id.to_string()),
            None,
            &data,
            false,
        );
    }

    /// A line of the conversation that is Shelltown's own, not the transcript's: this session was started in Claude Desktop or a
    /// terminal and Shelltown now drives it (decision 0025), or it came back from the archives (decision 0032). It takes the next
    /// place in the conversation (the transcript's next line will come after it) and is stored like any message, so that it
    /// survives a restart. `tag` makes the identifier of the line.
    pub(crate) fn note_in_transcript(
        &mut self,
        session_id: &str,
        uuid: &str,
        code: &str,
        tag: &str,
    ) {
        if self.o.count_only {
            return;
        }
        // What was left to read first: the notice goes after everything the other application wrote. Read with the usual
        // budget, slice by slice, never in one unbounded pass on the engine loop.
        let mut drained = false;
        for _ in 0..NOTE_DRAIN_SLICES {
            self.local.backlog.retain(|k| k != uuid);
            self.pump_tail(uuid, SLICE_BYTES);
            if !self.local.backlog.iter().any(|k| k == uuid) {
                drained = true;
                break;
            }
        }
        if !drained {
            log("note_continued.drain_cap", uuid);
        }
        let now = now_ms();
        let seq = self.next_seq();
        let Some(tail) = self.local.tails.get_mut(uuid) else {
            return;
        };
        let ordinal = tail.agg.reserve_ordinal();
        tail.agg.mark_driven_here();
        let cursor = tail_cursor(tail, now);
        if let Err(e) = self.store.cursor_put(&cursor) {
            log("store.cursor_put", &e.to_string());
        }
        let notice = system_notice(
            session_id,
            format!(
                "msg_{}",
                &sha256_hex(format!("{tag}|{uuid}|{ordinal}").as_bytes())[..24]
            ),
            ordinal,
            seq,
            now,
            code,
        );
        self.notice_line(session_id, notice, seq, None);
    }

    /// `/clear`: the same process goes on with a new conversation. The rest of the old transcript is read, a notice marks the
    /// change, and the new transcript is followed under the same session.
    pub(super) fn on_conversation_reset(
        &mut self,
        session_id: &str,
        old_uuid: &str,
        new_uuid: &str,
        cwd: Option<&str>,
    ) {
        let now = now_ms();
        let mut next_ordinal = 0;
        let mut messages = 0;
        // What was left to read of the old conversation first.
        self.pump_tail(old_uuid, usize::MAX / 2);
        if let Some(tail) = self.local.tails.remove(old_uuid) {
            self.local.targets.remove(&tail.token);
            next_ordinal = tail.agg.state().next_ordinal;
            messages = tail.agg.state().messages;
        }
        self.local
            .by_provider
            .insert(new_uuid.to_string(), session_id.to_string());
        // `/clear` in a CLI Shelltown hosts: the hook now speaks under the new identifier, and a permission request the CLI
        // closes itself must still read as "answered in the terminal".
        if self.hosted_has(session_id) {
            if let Some(dec) = &self.decisions {
                dec.mark_hosted(old_uuid, false);
                dec.mark_hosted(new_uuid, true);
            }
        }
        if let Err(e) = self.store.session_alias(new_uuid, session_id) {
            log("store.alias", &e.to_string());
        }
        let keep = !self.o.count_only;
        if keep {
            let seq = self.next_seq();
            let mut notice = system_notice(
                session_id,
                format!(
                    "msg_{}",
                    &sha256_hex(format!("reset|{new_uuid}").as_bytes())[..24]
                ),
                next_ordinal,
                seq,
                now,
                "notice.conversation_reset",
            );
            if let Err(e) = self.store.put_message(&mut notice) {
                log("store.put_message", &e.to_string());
            }
            self.emit_message(session_id, notice, seq);
        }
        let state = AggState {
            next_ordinal: next_ordinal + 1,
            messages: messages + 1,
            ..AggState::default()
        };
        self.ensure_tail(session_id, new_uuid, cwd, Some(state));
    }
}

/// The cursor of a transcript: where it was read to, and the reader's state.
fn tail_cursor(tail: &Tail, now: u64) -> Cursor {
    Cursor {
        key: tail.key.clone(),
        session_id: tail.session_id.clone(),
        offset: tail.reader.consumed(),
        dev: tail.reader.identity().map_or(0, |i| i.0),
        ino: tail.reader.identity().map_or(0, |i| i.1),
        size: tail.seen_size,
        mtime: now,
        state: serde_json::to_string(tail.agg.state()).unwrap_or_default(),
    }
}

/// `entrypoint` of a transcript, said as the application that started the conversation.
fn app_of_entrypoint(entrypoint: &str) -> ProviderRefApp {
    match entrypoint {
        shelltown_core::visibility::DESKTOP_ENTRYPOINT => ProviderRefApp::ClaudeDesktop,
        "cli" => ProviderRefApp::Terminal,
        "claude-vscode" => ProviderRefApp::Vscode,
        _ => ProviderRefApp::Other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_application_comes_from_the_entrypoint() {
        assert_eq!(
            app_of_entrypoint("claude-desktop"),
            ProviderRefApp::ClaudeDesktop
        );
        assert_eq!(app_of_entrypoint("cli"), ProviderRefApp::Terminal);
        assert_eq!(app_of_entrypoint("claude-vscode"), ProviderRefApp::Vscode);
        assert_eq!(app_of_entrypoint("sdk-cli"), ProviderRefApp::Other);
    }
}
