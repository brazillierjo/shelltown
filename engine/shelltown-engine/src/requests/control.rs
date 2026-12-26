//! Requests about the engine and the connection itself: the demo started and stopped, the diagnostics, the page's
//! visibility, a request cancelled.
use super::{bad_request, Res};
use crate::conn::ConnId;
use crate::engine::Engine;
use crate::util::process_usage;
use shelltown_core::protocol::*;

impl Engine {
    pub(super) fn h_demo_start(
        &mut self,
        conn: ConnId,
        p: DemoStartParams,
    ) -> Res<DemoStartResult> {
        if p.scenario.is_empty()
            || p.scenario.len() > 64
            || !p
                .scenario
                .bytes()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
        {
            return Err(bad_request());
        }
        let speed = p.speed.unwrap_or(1.0);
        if !speed.is_finite() || !(0.0..=1_000.0).contains(&speed) {
            return Err(bad_request());
        }
        // The demo speaks the language of the connection that starts it (see `DemoRun::locale`).
        let locale = self.conn_locale(conn);
        let demo = self.start_demo(&p.scenario, p.seed.unwrap_or(42), speed, locale)?;
        Ok(DemoStartResult { demo })
    }

    pub(super) fn h_demo_stop(&mut self, _conn: ConnId, _p: DemoStopParams) -> Res<DemoStopResult> {
        self.stop_demo();
        Ok(DemoStopResult {
            demo: self.demo_status.clone(),
        })
    }

    pub(super) fn h_diag_stats(
        &mut self,
        _conn: ConnId,
        _p: DiagStatsParams,
    ) -> Res<DiagStatsResult> {
        let (cpu_time_ms, footprint_bytes) = process_usage();
        let mut connections: Vec<DiagStatsConnections> = self
            .conns
            .values()
            .map(|c| DiagStatsConnections {
                id: c.wire_id.clone(),
                client_kind: c.client_kind.clone(),
                queued_frames: c.outbox.queued_frames() as u64,
                queued_bytes: c.outbox.queued_bytes() as u64,
                sent_bytes: c.outbox.sent_bytes(),
            })
            .collect();
        connections.sort_by(|a, b| a.id.cmp(&b.id));
        let s = &self.stats;
        Ok(DiagStatsResult {
            stats: DiagStats {
                uptime_ms: self.uptime_ms(),
                head_seq: self.seq,
                events: DiagStatsEvents {
                    emitted: s.emitted,
                    coalesced: s.coalesced,
                    resets: s.resets,
                },
                connections,
                hooks: DiagStatsHooks {
                    observed: 0,
                    permissions: 0,
                    handling_p50_us: None,
                    handling_p99_us: None,
                },
                transcripts: DiagStatsTranscripts {
                    files_watched: s.files_watched,
                    bytes_read: s.bytes_read,
                    bytes_appended: s.bytes_appended,
                    full_rereads: s.full_rereads,
                    lines_parsed: s.lines_parsed,
                    lines_ignored: s.lines_ignored,
                    lines_broken: s.lines_broken,
                    longest_line_bytes: s.longest_line,
                },
                agent_list_calls: s.agent_list_calls,
                process: DiagStatsProcess {
                    cpu_time_ms,
                    footprint_bytes,
                },
            },
        })
    }

    pub(super) fn h_client_visibility(
        &mut self,
        conn: ConnId,
        p: ClientSetVisibilityParams,
    ) -> Res<ClientSetVisibilityResult> {
        let was_hidden = self.conns.get(&conn).is_some_and(|c| c.hidden);
        if let Some(c) = self.conns.get_mut(&conn) {
            c.hidden = !p.visible;
        }
        if p.visible && was_hidden {
            self.catch_up(conn, "sync.return");
            self.terminal_views_back(conn);
        }
        Ok(ClientSetVisibilityResult {
            seq: self.conns.get(&conn).map_or(self.seq, |c| c.sent_seq),
        })
    }

    pub(super) fn h_request_cancel(
        &mut self,
        conn: ConnId,
        p: RequestCancelParams,
    ) -> Res<RequestCancelResult> {
        let cancelled = match self.in_flight.get_mut(&(conn, p.request_id)) {
            Some(state) => {
                state.cancelled = true;
                true
            }
            None => false,
        };
        Ok(RequestCancelResult { cancelled })
    }
}
