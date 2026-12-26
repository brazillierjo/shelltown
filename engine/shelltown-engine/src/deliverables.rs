//! Deliverables (issue #40): the files a session produced, per session and per project, and "Open" / "Show in Finder".
//!
//! Security rules:
//! - the list is derived from the transcript the engine already holds (like `session.changes`): no file is read to build it;
//! - the client never gives a path: it gives a session and a deliverable id. The engine rebuilds the list, finds the
//!   deliverable, and resolves its relative path under the project folder (`resolve_confined`: no `..`, no hidden part, no link
//!   that leaves the folder, regular file, bounded size). A path read from a transcript is only ever opened if it is in that
//!   list and passes that check;
//! - `reveal` selects the file in Finder and runs nothing. `open` hands the file to the application the Mac chooses, except
//!   for web pages and SVG: opened from `file:` they would run their scripts in a browser;
//! - `/usr/bin/open` with an argument array, allow-listed environment, never a shell; one open at a time (rate limit), as for
//!   "Open elsewhere". The engine cannot tell a click from a script of the main page, hence these bounds;
//! - a Claude artifact (issue #70) opens in the default browser: its link is the one the engine found again in the transcript,
//!   checked again with the strict rule of `artifacts::parse_url` (https, host `claude.ai`, `/artifact/<id>` or
//!   `/code/artifact/<id>`). The client gives its id, never a link. A demo's artifacts are fictional: not opened.
use crate::conn::ConnId;
use crate::engine::Engine;
use crate::engine::MEDIA_CHUNK;
use crate::open_elsewhere::fail;
use crate::requests::{chunk_at, not_found, ReqError, Res, REVIEW_SCAN_MAX};
use crate::util::base64_encode;
use shelltown_core::artifacts::parse_url;
use shelltown_core::deliverables::{
    check_default_open, image_mime, read_image_chunk, resolve_confined, Deliverables,
    DeliverablesBuilder, Refusal, MAX_DELIVERABLES,
};
use shelltown_core::neutralize::clip_chars;
use shelltown_core::protocol::*;
use std::path::PathBuf;
use std::time::Duration;

/// Tool calls read per session for a project list: the most recent. A project list is a menu, not an archive.
const PROJECT_SCAN_MAX: u64 = 4_000;
/// Sessions of a project read for its list: the most recently active.
const PROJECT_SESSIONS_MAX: usize = 60;
/// Items of a project list.
const PROJECT_ITEMS_MAX: usize = 200;
const RESOLVE_WAIT: Duration = Duration::from_millis(1_000);

impl Engine {
    /// The project folder of a session, when it exists on this Mac (not a demo, not a project without a folder).
    fn deliverable_root(&self, session: &Session) -> Option<String> {
        let entry = session
            .project_id
            .as_ref()
            .and_then(|p| self.projects.get(p))?;
        if entry.demo || entry.project.kind == ProjectKind::Virtual {
            return None;
        }
        entry.root.clone()
    }

    /// The deliverables of a session, with the head revision and whether older tool calls were left out. `with_text: false`
    /// for a listing.
    fn session_deliverables(
        &self,
        id: &str,
        max: u64,
        with_text: bool,
    ) -> Res<(Deliverables, bool, u64)> {
        let session = self.known_session(id)?;
        let mut builder = if with_text {
            DeliverablesBuilder::new(id)
        } else {
            DeliverablesBuilder::listing(id)
        };
        let (partial, head) = self.scan_tool_messages(id, max, |m| builder.push(m))?;
        let openable = self.deliverable_root(&session).is_some();
        Ok((builder.finish(openable, !self.is_demo(id)), partial, head))
    }

    pub(crate) fn h_session_deliverables(
        &mut self,
        _conn: ConnId,
        p: SessionDeliverablesParams,
    ) -> Res<SessionDeliverablesResult> {
        let (found, partial, head_rev) =
            self.session_deliverables(&p.session_id, REVIEW_SCAN_MAX, true)?;
        Ok(SessionDeliverablesResult {
            deliverables: found.items,
            omitted: found.omitted,
            partial,
            head_rev,
        })
    }

    /// The deliverables of every session of a project (the most recently active ones), without text.
    pub(crate) fn h_project_deliverables(
        &mut self,
        _conn: ConnId,
        p: ProjectDeliverablesParams,
    ) -> Res<ProjectDeliverablesResult> {
        if !self.projects.contains_key(&p.project_id) {
            return Err(not_found());
        }
        let mut sessions: Vec<(u64, String, Option<String>)> = self
            .sessions
            .values()
            .filter(|e| e.session.project_id.as_deref() == Some(p.project_id.as_str()))
            .map(|e| {
                (
                    e.session.last_signal_at.unwrap_or(e.session.state_since),
                    e.session.id.clone(),
                    e.session.title.clone(),
                )
            })
            .collect();
        sessions.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        let sessions_omitted = sessions.len().saturating_sub(PROJECT_SESSIONS_MAX) as u64;
        sessions.truncate(PROJECT_SESSIONS_MAX);
        let sessions_read = sessions.len() as u64;
        let mut items: Vec<ProjectDeliverable> = Vec::new();
        for (_, id, title) in sessions {
            // A list: the texts stay in the conversation's own view.
            let Ok((found, _, _)) = self.session_deliverables(&id, PROJECT_SCAN_MAX, false) else {
                continue;
            };
            let title = title.map(|t| clip_chars(&t, 200).to_string());
            for d in found.items {
                items.push(ProjectDeliverable {
                    session_id: id.clone(),
                    session_title: title.clone(),
                    deliverable: d,
                });
            }
        }
        items.sort_by(|a, b| {
            b.deliverable
                .last_at
                .cmp(&a.deliverable.last_at)
                .then(a.session_id.cmp(&b.session_id))
                .then(sort_name(&a.deliverable).cmp(sort_name(&b.deliverable)))
        });
        let total = items.len();
        items.truncate(PROJECT_ITEMS_MAX);
        Ok(ProjectDeliverablesResult {
            omitted: total.saturating_sub(PROJECT_ITEMS_MAX) as u64,
            items,
            sessions_read,
            sessions_omitted,
        })
    }

    /// A deliverable the client names that Shelltown may open, found again in the transcript (what the client names must be
    /// something the session produced).
    fn listed_deliverable(&self, session_id: &str, deliverable_id: &str) -> Res<Deliverable> {
        let (found, _, _) = self.session_deliverables(session_id, REVIEW_SCAN_MAX, false)?;
        found
            .items
            .into_iter()
            .find(|d| d.id == deliverable_id && d.openable)
            .ok_or_else(not_on_disk)
    }

    /// The file of a listed deliverable: its relative path and the project folder it is resolved under. `not_found` for
    /// anything not on this Mac's disk (an artifact has no file).
    fn file_of(&self, session_id: &str, item: &Deliverable) -> Res<(String, PathBuf)> {
        let session = self.known_session(session_id)?;
        let root = self.deliverable_root(&session).ok_or_else(not_on_disk)?;
        let rel = item
            .path
            .as_ref()
            .map(|p| p.display.clone())
            .ok_or_else(not_on_disk)?;
        Ok((rel, self.folder_checked(&root)?))
    }

    /// Runs `work` on the file of a deliverable under the file guard (a stuck disk costs the engine at most `RESOLVE_WAIT`).
    fn on_deliverable_file<T: Send + 'static>(
        &self,
        deliverable_id: &str,
        folder: &std::path::Path,
        work: impl FnOnce() -> Result<T, Refusal> + Send + 'static,
    ) -> Res<T> {
        self.guard
            .call(
                format!("deliverable:{deliverable_id}"),
                folder,
                RESOLVE_WAIT,
                work,
            )
            .map_err(|_| ReqError::new(ErrorCode::NotAvailable))?
            .map_err(refusal_error)
    }

    /// "Open" / "Show in Finder" for a deliverable, "Open in the browser" for an artifact. See the rules at the top of this file.
    pub(crate) fn h_deliverable_open(
        &mut self,
        _conn: ConnId,
        p: DeliverableOpenParams,
    ) -> Res<DeliverableOpenResult> {
        // Handled again once its open ran: that open's answer, not the checks again.
        if let Some(ok) = self.open_ran() {
            return self
                .opened(ok, &p.deliverable_id)
                .map(|()| DeliverableOpenResult { done: true });
        }
        let reveal = p.action == DeliverableOpenParamsAction::Reveal;
        let item = self.listed_deliverable(&p.session_id, &p.deliverable_id)?;
        if let Some(artifact) = &item.artifact {
            // Nothing to show in Finder. The link is checked again, whatever built it.
            let url = artifact.url.as_str();
            if reveal || parse_url(url).is_none() {
                return Err(crate::requests::bad_request());
            }
            self.run_open(&p.deliverable_id, &[url])?;
            return Ok(DeliverableOpenResult { done: true });
        }
        let (rel, folder) = self.file_of(&p.session_id, &item)?;
        // Web pages and SVG run scripts when a browser opens them from `file:`. Showing them in Finder stays possible.
        if !reveal && (item.kind == DeliverableKind::Web || item.format == "svg") {
            return Err(fail(ErrorCode::CapabilityDenied, "deliverable.open_unsafe"));
        }
        let dir = folder.clone();
        let file = self.on_deliverable_file(&p.deliverable_id, &folder, move || {
            let file = resolve_confined(&dir, &rel)?;
            if !reveal {
                check_default_open(&file)?;
            }
            Ok(file)
        })?;
        let target = file.to_str().ok_or_else(crate::requests::bad_request)?;
        let args: &[&str] = if reveal { &["-R", target] } else { &[target] };
        self.run_open(&p.deliverable_id, args)?;
        Ok(DeliverableOpenResult { done: true })
    }

    /// An image deliverable as it is on the disk now, in chunks (`deliverable.read`). Same confinement as `deliverable.open`;
    /// the first bytes must be the signature of the format. A demo session gets a picture drawn by the engine.
    pub(crate) fn h_deliverable_read(
        &mut self,
        _conn: ConnId,
        p: DeliverableReadParams,
    ) -> Res<DeliverableReadResult> {
        let offset = p.offset.unwrap_or(0);
        let chunk = MEDIA_CHUNK as usize;
        let (mime, size, data) = if let Some(bytes) = self.demo_deliverable_image(&p)? {
            let data = chunk_at(bytes, offset, chunk).ok_or_else(crate::requests::bad_request)?;
            (
                DeliverableReadResultMime::ImagePng,
                bytes.len() as u64,
                data.to_vec(),
            )
        } else {
            let item = self.listed_deliverable(&p.session_id, &p.deliverable_id)?;
            let (rel, folder) = self.file_of(&p.session_id, &item)?;
            let mime = image_mime(&item.format).ok_or_else(not_an_image)?;
            let dir = folder.clone();
            let (size, data) = self.on_deliverable_file(&p.deliverable_id, &folder, move || {
                read_image_chunk(&dir, &rel, mime, offset, chunk)
            })?;
            (mime, size, data)
        };
        Ok(DeliverableReadResult {
            mime,
            size,
            offset,
            eof: offset + data.len() as u64 >= size,
            data: base64_encode(&data),
        })
    }

    /// The picture of a PNG deliverable of a demo session (drawn by the code), `None` for a session that is not a demo.
    fn demo_deliverable_image(&self, p: &DeliverableReadParams) -> Res<Option<&'static [u8]>> {
        if !self.is_demo(&p.session_id) {
            return Ok(None);
        }
        let (found, _, _) = self.session_deliverables(&p.session_id, REVIEW_SCAN_MAX, false)?;
        let item = found
            .items
            .into_iter()
            .find(|d| d.id == p.deliverable_id)
            .ok_or_else(not_on_disk)?;
        match image_mime(&item.format) {
            Some(DeliverableReadResultMime::ImagePng) => {
                Ok(crate::demo::demo_media_bytes("med_demo_chart"))
            }
            _ => Err(not_an_image()),
        }
    }
}

fn not_on_disk() -> ReqError {
    fail(ErrorCode::NotFound, "deliverable.not_on_disk")
}

/// What orders deliverables written at the same time in the same session: the path of a file, the link of an artifact.
fn sort_name(d: &Deliverable) -> &str {
    match (&d.path, &d.artifact) {
        (Some(p), _) => &p.display,
        (None, Some(a)) => &a.url,
        (None, None) => "",
    }
}

fn not_an_image() -> ReqError {
    fail(ErrorCode::CapabilityDenied, "deliverable.not_an_image")
}

/// What the client is told when the disk refuses a deliverable.
fn refusal_error(r: Refusal) -> ReqError {
    match r {
        Refusal::TooBig => fail(ErrorCode::CapabilityDenied, "deliverable.too_big"),
        Refusal::Override => fail(ErrorCode::CapabilityDenied, "deliverable.open_override"),
        Refusal::NotImage => not_an_image(),
        Refusal::Path | Refusal::File => fail(ErrorCode::NotFound, "deliverable.not_on_disk"),
    }
}

// The bound on a project list is part of the contract; this keeps the constants honest.
const _: () = assert!(PROJECT_ITEMS_MAX >= MAX_DELIVERABLES);
