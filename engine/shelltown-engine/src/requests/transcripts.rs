//! Transcripts: pages of messages (drawn from the seed in demo mode), what a session changed according to its tool
//! calls, and the subscriptions to a transcript or to a raw journal.
use super::{bad_request, from_store, not_found, Res, ReviewScan, REVIEW_SCAN_MAX};
use crate::conn::ConnId;
use crate::demo::demo_message;
use crate::engine::{Engine, MAX_FRAME_BYTES, PAGE_MAX};
use shelltown_core::protocol::*;
use shelltown_store::PageRequest;

impl Engine {
    pub(super) fn h_transcript_page(
        &mut self,
        _conn: ConnId,
        p: TranscriptPageParams,
    ) -> Res<TranscriptPageResult> {
        let limit = p.limit.unwrap_or(50).clamp(1, PAGE_MAX);
        let max_bytes = (MAX_FRAME_BYTES / 2) as usize;
        if self.is_demo(&p.session_id) {
            return self.demo_page(&p, limit, max_bytes);
        }
        self.known_session(&p.session_id)?;
        let newer = p.direction == Some(TranscriptPageParamsDirection::Newer);
        let page = self
            .store
            .page(&PageRequest {
                session_id: p.session_id,
                subagent: p.subagent_id,
                cursor: p.cursor,
                newer,
                around: p.around,
                limit,
                max_bytes,
            })
            .map_err(from_store)?;
        Ok(TranscriptPageResult {
            messages: page.messages,
            older_cursor: page.older_cursor,
            newer_cursor: page.newer_cursor,
            total: page.total,
            head_rev: page.head_rev,
        })
    }

    /// The messages of a session that hold a tool call, in order, one at a time (the simulated ones in demo mode): what the
    /// review and the deliverables are built from. Returns whether older tool calls were left out, and the head revision.
    pub(crate) fn scan_tool_messages(
        &self,
        session_id: &str,
        max: u64,
        mut visit: impl FnMut(&Message),
    ) -> Res<(bool, u64)> {
        if self.is_demo(session_id) {
            let Some(demo) = &self.demo else {
                return Err(not_found());
            };
            let total = self
                .sessions
                .get(session_id)
                .map_or(0, |e| e.session.stats.messages);
            let extra = demo.extra.get(session_id);
            for ordinal in 0..total {
                let message = extra
                    .and_then(|list| list.iter().find(|m| m.ordinal == ordinal))
                    .cloned()
                    .unwrap_or_else(|| {
                        demo_message(session_id, demo.run.seed, demo.run.locale, ordinal)
                    });
                visit(&message);
            }
            let head = extra
                .and_then(|list| list.iter().map(|m| m.rev).max())
                .unwrap_or(1);
            return Ok((false, head));
        }
        self.known_session(session_id)?;
        let partial = self
            .store
            .for_each_tool_message(session_id, max, |m| visit(&m))
            .map_err(from_store)?;
        Ok((
            partial,
            self.store.head_rev(session_id).map_err(from_store)?,
        ))
    }

    /// What the session changed and which checks it ran, from the messages already held (or the simulated ones in demo mode).
    pub(super) fn h_session_changes(
        &mut self,
        _conn: ConnId,
        p: SessionChangesParams,
    ) -> Res<SessionChangesResult> {
        let scan = self.review_of(&p.session_id)?;
        Ok(SessionChangesResult {
            files: scan.review.files,
            checks: scan.review.checks,
            files_omitted: scan.review.files_omitted,
            checks_omitted: scan.review.checks_omitted,
            partial: scan.partial,
            pull_requests: scan.links,
            head_rev: scan.head_rev,
        })
    }

    /// What a session changed, checked and printed, from one bounded scan of its tool calls (the review, the handover note and the
    /// pull request addresses all start here).
    pub(crate) fn review_of(&self, id: &str) -> Res<ReviewScan> {
        let mut builder = shelltown_core::review::ReviewBuilder::new();
        let mut links = shelltown_core::pullrequest::LinkBuilder::new();
        let (partial, head_rev) = self.scan_tool_messages(id, REVIEW_SCAN_MAX, |m| {
            builder.push(m);
            links.push(m);
        })?;
        Ok(ReviewScan {
            review: builder.finish(),
            links: links.finish(),
            partial,
            head_rev,
        })
    }

    /// Simulated conversation: drawn from the seed and the position, reading it again gives the same bytes.
    fn demo_page(
        &self,
        p: &TranscriptPageParams,
        limit: u64,
        max_bytes: usize,
    ) -> Res<TranscriptPageResult> {
        let Some(demo) = &self.demo else {
            return Err(not_found());
        };
        let total = self
            .sessions
            .get(&p.session_id)
            .map_or(0, |e| e.session.stats.messages);
        let extra = demo.extra.get(&p.session_id);
        let head_rev = extra
            .and_then(|list| list.iter().map(|m| m.rev).max())
            .unwrap_or(1);
        if let Some(sub) = &p.subagent_id {
            // Only the assistants of the demo team have a conversation.
            let messages = if sub.starts_with("demo-team-") {
                crate::demo::demo_subagent_messages(
                    &p.session_id,
                    sub,
                    demo.run.seed,
                    demo.run.locale,
                )
            } else {
                Vec::new()
            };
            let total = messages.len() as u64;
            return Ok(TranscriptPageResult {
                messages,
                older_cursor: None,
                newer_cursor: None,
                total,
                head_rev,
            });
        }
        let at = |ordinal: u64| {
            extra
                .and_then(|list| list.iter().find(|m| m.ordinal == ordinal))
                .cloned()
                .unwrap_or_else(|| {
                    demo_message(&p.session_id, demo.run.seed, demo.run.locale, ordinal)
                })
        };
        let anchor = match &p.cursor {
            Some(c) => Some(
                c.strip_prefix("o:")
                    .and_then(|d| d.parse::<u64>().ok())
                    .ok_or_else(bad_request)?,
            ),
            None => None,
        };
        let newer = p.direction == Some(TranscriptPageParamsDirection::Newer);
        let (start, end) = if let Some(around) = &p.around {
            let ordinal = around
                .rsplit('_')
                .next()
                .and_then(|d| d.parse::<u64>().ok())
                .filter(|o| *o < total)
                .ok_or_else(not_found)?;
            let start = ordinal.saturating_sub(limit / 2);
            (start, (start + limit).min(total))
        } else {
            match anchor {
                Some(a) if newer => ((a + 1).min(total), (a + 1 + limit).min(total)),
                Some(a) => (a.min(total).saturating_sub(limit), a.min(total)),
                None => (total.saturating_sub(limit), total),
            }
        };
        let mut messages = Vec::new();
        let mut bytes = 0usize;
        // We start from the anchor point: what falls at the cut is the farthest from it.
        let order: Vec<u64> = if newer {
            (start..end).collect()
        } else {
            (start..end).rev().collect()
        };
        for ordinal in order {
            let message = at(ordinal);
            bytes += serde_json::to_string(&message).map_or(0, |s| s.len());
            if bytes > max_bytes && !messages.is_empty() {
                break;
            }
            messages.push(message);
        }
        messages.sort_by_key(|m| m.ordinal);
        let first = messages.first().map(|m| m.ordinal);
        let last = messages.last().map(|m| m.ordinal);
        Ok(TranscriptPageResult {
            messages,
            older_cursor: first.filter(|f| *f > 0).map(|f| format!("o:{f}")),
            newer_cursor: last.filter(|l| l + 1 < total).map(|l| format!("o:{l}")),
            total,
            head_rev,
        })
    }

    pub(super) fn h_transcript_subscribe(
        &mut self,
        conn: ConnId,
        p: TranscriptSubscribeParams,
    ) -> Res<TranscriptSubscribeResult> {
        self.known_session(&p.session_id)?;
        let result = if self.is_demo(&p.session_id) {
            let extra = self.demo.as_ref().and_then(|d| d.extra.get(&p.session_id));
            let head_rev = extra
                .and_then(|list| list.iter().map(|m| m.rev).max())
                .unwrap_or(1);
            let changed = match (p.since_rev, extra) {
                (Some(since), Some(list)) => {
                    list.iter().filter(|m| m.rev > since).cloned().collect()
                }
                _ => Vec::new(),
            };
            TranscriptSubscribeResult {
                head_rev,
                changed,
                resync_required: false,
            }
        } else {
            match p.since_rev {
                Some(since) => {
                    let c = self
                        .store
                        .messages_since(&p.session_id, since, 200)
                        .map_err(from_store)?;
                    TranscriptSubscribeResult {
                        head_rev: c.head_rev,
                        changed: c.messages,
                        resync_required: c.resync_required,
                    }
                }
                None => TranscriptSubscribeResult {
                    head_rev: self.store.head_rev(&p.session_id).map_err(from_store)?,
                    changed: Vec::new(),
                    resync_required: false,
                },
            }
        };
        if let Some(c) = self.conns.get_mut(&conn) {
            c.subscriptions.insert(p.session_id.clone());
        }
        Ok(result)
    }

    pub(super) fn h_transcript_unsubscribe(
        &mut self,
        conn: ConnId,
        p: TranscriptUnsubscribeParams,
    ) -> Res<TranscriptUnsubscribeResult> {
        if let Some(c) = self.conns.get_mut(&conn) {
            c.subscriptions.remove(&p.session_id);
        }
        Ok(TranscriptUnsubscribeResult::default())
    }

    pub(super) fn h_journal_subscribe(
        &mut self,
        conn: ConnId,
        p: JournalSubscribeParams,
    ) -> Res<JournalSubscribeResult> {
        self.known_session(&p.session_id)?;
        if let Some(c) = self.conns.get_mut(&conn) {
            c.journal.insert(p.session_id.clone());
        }
        Ok(self.rawlog_snapshot(&p.session_id))
    }

    pub(super) fn h_journal_unsubscribe(
        &mut self,
        conn: ConnId,
        p: JournalUnsubscribeParams,
    ) -> Res<JournalUnsubscribeResult> {
        if let Some(c) = self.conns.get_mut(&conn) {
            c.journal.remove(&p.session_id);
        }
        Ok(JournalUnsubscribeResult::default())
    }
}
