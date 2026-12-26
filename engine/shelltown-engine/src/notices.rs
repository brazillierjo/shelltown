//! Notices: what Shelltown did to or around a conversation ("Continued in Shelltown", "Brought back from the archives", a handover,
//! a hand-back). Each one is a system line stored in the conversation (the export shows it) and is ALSO published as
//! `session.notice`, since the conversation itself is now the CLI's terminal and shows no Shelltown line. `session.details` lists
//! the recent ones, kept in the store's metadata so that they survive a restart. The line a `/clear` leaves
//! (`notice.conversation_reset`) is not one: it is the CLI's own fact, which its terminal shows.
use crate::engine::{Audience, Engine};
use crate::util::{log, now_ms};
use shelltown_core::label::Label;
use shelltown_core::protocol::*;
use std::collections::HashMap;

/// Notices listed in `session.details`.
const KEEP: usize = 8;
const KEEP_MS: u64 = 86_400_000;

#[derive(Default)]
pub struct NoticesState {
    /// Demo mode: the simulated sessions are not stored.
    pub demo: HashMap<String, Vec<SessionNotice>>,
}

fn meta_key(sid: &str) -> String {
    format!("notices.{sid}")
}

/// The recent ones, oldest first, `notice` added: 8 at most, none older than 24 h.
fn kept(
    mut list: Vec<SessionNotice>,
    notice: Option<SessionNotice>,
    now: u64,
) -> Vec<SessionNotice> {
    list.extend(notice);
    list.retain(|n| now.saturating_sub(n.at) <= KEEP_MS);
    let extra = list.len().saturating_sub(KEEP);
    list.drain(..extra);
    list
}

/// The notice a stored system line carries, if it is one.
fn notice_of(line: &Message, link: Option<&str>) -> Option<SessionNotice> {
    let block = line.blocks.iter().find_map(|b| match b {
        Block::NoticeBlock(n) => Some(n),
        _ => None,
    })?;
    Some(SessionNotice {
        id: line.id.clone(),
        at: line.created_at,
        level: match block.level {
            NoticeBlockLevel::Info => SessionNoticeLevel::Info,
            _ => SessionNoticeLevel::Warning,
        },
        label: block.label.clone(),
        link: link.map(|s| SessionNoticeLink {
            session_id: s.to_string(),
        }),
    })
}

impl Engine {
    /// The recent notices of a session, for `session.details`.
    pub(crate) fn session_notices(&self, sid: &str) -> Vec<SessionNotice> {
        let list = if let Some(list) = self.notices.demo.get(sid) {
            list.clone()
        } else {
            self.store
                .meta(&meta_key(sid))
                .ok()
                .flatten()
                .and_then(|text| serde_json::from_str(&text).ok())
                .unwrap_or_default()
        };
        kept(list, None, now_ms())
    }

    /// A notice line was stored (or, for a simulated session, shown): it is published and remembered.
    fn notice_published(&mut self, sid: &str, line: &Message, link: Option<&str>) {
        let Some(notice) = notice_of(line, link) else {
            return;
        };
        let list = kept(self.session_notices(sid), Some(notice.clone()), now_ms());
        if self.is_demo(sid) {
            self.notices.demo.insert(sid.to_string(), list);
        } else if let Err(e) = serde_json::to_string(&list)
            .map_err(|e| e.to_string())
            .and_then(|text| {
                self.store
                    .set_meta(&meta_key(sid), &text)
                    .map_err(|e| e.to_string())
            })
        {
            log("store.notices", &e);
        }
        self.emit(
            "session.notice",
            Audience::All,
            None,
            &SessionNoticeEvent {
                session_id: sid.to_string(),
                notice,
            },
        );
    }

    /// One notice in a conversation: a line stored like any message, shown after what is there (the simulated ones: kept in
    /// memory), and published. `link`: the other conversation it is about.
    pub(crate) fn add_notice(&mut self, sid: &str, label: Label, link: Option<&str>) {
        let now = now_ms();
        if self.is_demo(sid) {
            let Some(entry) = self.sessions.get(sid) else {
                return;
            };
            let ordinal = entry.session.stats.messages;
            let mut notice = crate::local::system_notice_label(
                sid,
                format!("msg_{}", shelltown_core::ids::random_hex(12)),
                ordinal,
                0,
                now,
                label,
            );
            self.emit_demo_message(&mut notice);
            self.notice_published(sid, &notice, link);
            if let Some(demo) = &mut self.demo {
                demo.extra.entry(sid.to_string()).or_default().push(notice);
            }
            if let Some(entry) = self.sessions.get_mut(sid) {
                entry.session.stats.messages = ordinal + 1;
            }
            self.session_changed(sid, false);
            return;
        }
        if !self.sessions.contains_key(sid) {
            return;
        }
        let seq = self.next_seq();
        // A Claude conversation Shelltown reads from its transcript has a counter: the notice takes the next place and the lines that
        // follow come after it. Any other (a Codex thread) has none: the notice goes after everything shown so far.
        let reserved = self
            .sessions
            .get(sid)
            .and_then(|e| e.provider_id.clone())
            .and_then(|uuid| self.local.reserve_ordinal(&uuid));
        let ordinal = reserved.unwrap_or_else(|| {
            1_000_000
                + seq
                + self
                    .sessions
                    .get(sid)
                    .map_or(0, |e| e.session.stats.messages)
        });
        let notice = crate::local::system_notice_label(
            sid,
            format!("msg_{}", shelltown_core::ids::random_hex(12)),
            ordinal,
            seq,
            now,
            label,
        );
        self.notice_line(sid, notice, seq, link);
    }

    /// The one way a notice line of a real session is written: stored, published, and sent to the transcript's subscribers.
    pub(crate) fn notice_line(
        &mut self,
        sid: &str,
        mut line: Message,
        seq: u64,
        link: Option<&str>,
    ) {
        if let Err(e) = self.store.put_message(&mut line) {
            log("store.put_message", &e.to_string());
        }
        self.notice_published(sid, &line, link);
        self.emit_message(sid, line, seq);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn n(id: &str, at: u64) -> SessionNotice {
        SessionNotice {
            id: id.into(),
            at,
            level: SessionNoticeLevel::Info,
            label: Label::new("notice.unarchived"),
            link: None,
        }
    }

    #[test]
    fn the_details_keep_the_eight_most_recent_notices_of_the_last_day() {
        let now = 10 * KEEP_MS;
        let old = n("old", now - KEEP_MS - 1);
        let list: Vec<SessionNotice> = (0..9).map(|i| n(&format!("n{i}"), now - 9 + i)).collect();
        let out = kept([vec![old], list].concat(), Some(n("new", now)), now);
        let ids: Vec<&str> = out.iter().map(|n| n.id.as_str()).collect();
        assert_eq!(ids, ["n2", "n3", "n4", "n5", "n6", "n7", "n8", "new"]);
    }

    #[test]
    fn a_stored_line_without_a_notice_block_publishes_nothing() {
        let mut line =
            crate::local::system_notice("ses_x", "msg_a".into(), 0, 0, 5, "notice.unarchived");
        let notice = notice_of(&line, Some("ses_y")).unwrap();
        assert_eq!(notice.id, "msg_a");
        assert_eq!(notice.link.unwrap().session_id, "ses_y");
        line.blocks.clear();
        assert!(notice_of(&line, None).is_none());
    }
}
