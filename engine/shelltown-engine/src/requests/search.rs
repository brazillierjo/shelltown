//! Search: sent off to the read thread so that the engine stays available, answered when it comes back, unless it was
//! cancelled in the meantime.
use super::{bad_request, InFlight, ReqError};
use crate::conn::ConnId;
use crate::engine::Engine;
use crate::util::log;
use shelltown_core::protocol::*;
use shelltown_store::{SearchOutcome, SearchRequest};

impl Engine {
    pub(super) fn h_search(&mut self, conn: ConnId, id: &str, p: SearchParams) {
        if p.query.len() > 1_024 {
            self.respond_error(conn, id, bad_request());
            return;
        }
        if let Some(cursor) = &p.cursor {
            if cursor
                .strip_prefix("c:")
                .and_then(|d| d.parse::<u64>().ok())
                .is_none()
            {
                self.respond_error(conn, id, bad_request());
                return;
            }
        }
        let scope = p.scope.unwrap_or(SearchParamsScope {
            session_id: None,
            project_id: None,
        });
        let kinds: Vec<SearchHitKind> = p
            .kinds
            .unwrap_or_default()
            .into_iter()
            .map(|k| match k {
                SearchParamsKinds::Session => SearchHitKind::Session,
                SearchParamsKinds::Message => SearchHitKind::Message,
                SearchParamsKinds::Room => SearchHitKind::Room,
                SearchParamsKinds::Project => SearchHitKind::Project,
            })
            .collect();
        let first_page = p.cursor.is_none();
        let request = SearchRequest {
            query: p.query.clone(),
            session_id: scope.session_id,
            project_id: scope.project_id,
            kinds: kinds.clone(),
            cursor: p.cursor,
            limit: p.limit.unwrap_or(20).clamp(1, 100),
        };
        self.in_flight.insert(
            (conn, id.to_string()),
            InFlight {
                cancelled: false,
                query: p.query,
                first_page,
                kinds,
            },
        );
        // The search goes off to the reading thread: the engine stays available. Without it (in-memory database), it runs here.
        if let Err(job) = self.submit_search(conn, id.to_string(), request) {
            let (c, i, r) = *job;
            let outcome = self.store.search(&r).map_err(|e| e.to_string());
            self.on_search_done(c, i, outcome);
        }
    }

    pub fn on_search_done(
        &mut self,
        conn: ConnId,
        id: String,
        outcome: Result<SearchOutcome, String>,
    ) {
        let Some(state) = self.in_flight.remove(&(conn, id.clone())) else {
            return;
        };
        if state.cancelled {
            self.respond_error(conn, &id, ReqError::new(ErrorCode::Cancelled));
            return;
        }
        let result = match outcome {
            Ok(mut found) => {
                // Simulated names are not in the database.
                if state.first_page
                    && (state.kinds.is_empty() || state.kinds.contains(&SearchHitKind::Session))
                {
                    let needle = state.query.trim().to_lowercase();
                    if !needle.is_empty() {
                        let mut demo: Vec<&Session> = self
                            .sessions
                            .values()
                            .filter(|e| e.demo)
                            .map(|e| &e.session)
                            .filter(|s| {
                                s.title
                                    .as_ref()
                                    .is_some_and(|t| t.to_lowercase().contains(&needle))
                            })
                            .collect();
                        demo.sort_by(|a, b| a.id.cmp(&b.id));
                        for s in demo.into_iter().take(20) {
                            found.hits.push(SearchHit {
                                kind: SearchHitKind::Session,
                                score: 0.5,
                                title: s.title.clone().unwrap_or_default(),
                                snippet: vec![SearchHitSnippet {
                                    text: s.title.clone().unwrap_or_default(),
                                    match_: true,
                                }],
                                at: Some(s.started_at),
                                session_id: Some(s.id.clone()),
                                message_id: None,
                                role: None,
                                room_id: Some(s.room_id.clone()),
                                project_id: s.project_id.clone(),
                            });
                        }
                    }
                }
                Ok(SearchResult {
                    hits: found.hits,
                    next_cursor: found.next_cursor,
                    indexing: self.local.indexing,
                })
            }
            Err(e) => {
                log("search.failed", &e);
                Err(ReqError::new(ErrorCode::Internal))
            }
        };
        self.respond(conn, &id, result);
    }
}
