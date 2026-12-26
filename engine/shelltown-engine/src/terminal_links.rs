//! ⌘-click on a path the CLI printed in a terminal (issue #127, `terminal.openPath`). What a terminal shows is untrusted:
//! the page sends only the text it clicked, and the engine
//! - takes it only right after a real click or key in the window (`host.input`),
//! - checks that the text is on its own copy of that terminal's screen (one row, or rows that wrap into each other),
//! - resolves it itself from the folder the terminal started in (`termlinks::resolve`: no link, no way out of the project,
//!   no executable, script, installer or web page),
//! - opens a file in the default app or shows a folder in Finder when it is inside the project,
//! - and asks on the notch first (`open_path`, the full path shown) when it is anywhere else.
//!
//! The path is never sent back to a client. Addresses are not handled here: the page gives them to the host's own sheet.
use crate::conn::ConnId;
use crate::decisions::helper_text as gt;
use crate::engine::Engine;
use crate::gestures::GestureCtx;
use crate::open_elsewhere::fail;
use crate::requests::{bad_request, not_found, Res};
use crate::util::{log, now_ms};
use shelltown_core::protocol::*;
use shelltown_core::termlinks::{self, LinkRefusal, LinkTarget};
use std::path::{Path, PathBuf};
use std::time::Duration;

const RESOLVE_WAIT: Duration = Duration::from_millis(1_000);
/// Most rows a path can wrap over.
const WRAP_ROWS: usize = 4;
const KEY: &str = "terminal-link";

/// Is `text` printed on the screen: inside one row, or across up to `WRAP_ROWS` rows that run into each other?
fn on_screen(rows: &[String], text: &str) -> bool {
    let text = text.trim();
    if text.is_empty() {
        return false;
    }
    (0..rows.len()).any(|i| {
        let end = (i + WRAP_ROWS).min(rows.len());
        (i + 1..=end).any(|j| rows[i..j].concat().contains(text))
    })
}

fn refusal(r: LinkRefusal) -> crate::requests::ReqError {
    match r {
        LinkRefusal::Text => bad_request(),
        LinkRefusal::Missing => not_found(),
        LinkRefusal::Unsafe => fail(ErrorCode::CapabilityDenied, "link.unsafe"),
    }
}

fn open_args(t: &LinkTarget) -> Option<Vec<String>> {
    let p = t.path.to_str()?.to_string();
    Some(if t.is_dir {
        vec!["-R".into(), p]
    } else {
        vec![p]
    })
}

impl Engine {
    pub(crate) fn h_terminal_open_path(
        &mut self,
        conn: ConnId,
        p: TerminalOpenPathParams,
    ) -> Res<TerminalOpenPathResult> {
        // Handled again once its open ran: that open's answer, not the checks again.
        if let Some(ok) = self.open_ran() {
            return self.opened(ok, KEY).map(|()| {
                TerminalOpenPathResult::Opened(TerminalOpenPathResultOpened {
                    status: Default::default(),
                })
            });
        }
        if !self.native_input_attests_gesture(now_ms()) {
            return Err(crate::handover::denied("cap.terminal.unattested"));
        }
        let id = self
            .terminal_owner(conn, &p.subscription_id)
            .ok_or_else(not_found)?;
        let view = if crate::shell::is_shell(&id) {
            self.shell_link_view(&id)
        } else {
            self.hosted_link_view(&id)
        };
        let (cwd, rows) = view.ok_or_else(not_found)?;
        if !on_screen(&rows, &p.text) {
            return Err(not_found());
        }
        let home = Some(PathBuf::from(&self.o.home));
        let text = p.text.clone();
        let base = cwd.clone();
        let target = self
            .guard
            .call(
                format!("terminal-link:{id}"),
                &cwd,
                RESOLVE_WAIT,
                move || termlinks::resolve(&base, Some(&base), home.as_deref(), &text),
            )
            .map_err(|_| crate::requests::ReqError::new(ErrorCode::NotAvailable))?
            .map_err(refusal)?;
        let args = open_args(&target).ok_or_else(bad_request)?;
        if target.inside {
            let refs: Vec<&str> = args.iter().map(String::as_str).collect();
            self.run_open(KEY, &refs)?;
            return Ok(TerminalOpenPathResult::Opened(
                TerminalOpenPathResultOpened {
                    status: Default::default(),
                },
            ));
        }
        let full = target.path.to_string_lossy().into_owned();
        let body = if target.is_dir {
            "gx.open.body_folder"
        } else {
            "gx.open.body_file"
        };
        let fields = vec![DisplayField {
            path: gt("gx.open.path", &[]),
            type_: DisplayFieldType::String,
            value: full,
            flagged: None,
        }];
        let status = self.start_gesture(
            conn,
            GestureKind::OpenPath,
            &gt("gx.open.title", &[]),
            &gt(body, &[]),
            fields,
            false,
            GestureCtx::OpenPath {
                path: target.path,
                is_dir: target.is_dir,
            },
            None,
        )?;
        Ok(TerminalOpenPathResult::NeedsGesture(status))
    }

    /// The notch confirmed: what is opened is the path it showed, checked again now (it may have changed since).
    pub(crate) fn finish_open_path(&mut self, path: &Path, is_dir: bool) -> bool {
        let wanted = path.to_path_buf();
        let again = self
            .guard
            .call(format!("{KEY}:confirm"), path, RESOLVE_WAIT, move || {
                termlinks::resolve_path(None, &wanted)
            });
        match again {
            Ok(Ok(t)) if t.path == path && t.is_dir == is_dir => match open_args(&t) {
                Some(args) => self.open_confirmed(args),
                None => false,
            },
            _ => {
                log("terminal_link.changed", "");
                false
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(v: &[&str]) -> Vec<String> {
        v.iter().map(ToString::to_string).collect()
    }

    #[test]
    fn text_must_be_on_the_screen() {
        let r = rows(&["see src/main.rs:42 now", "other"]);
        assert!(on_screen(&r, "src/main.rs:42"));
        assert!(!on_screen(&r, "src/other.rs"));
        assert!(!on_screen(&r, "  "));
    }

    #[test]
    fn wrapped_text_is_joined_across_rows() {
        let r = rows(&["open /Users/me/a-very-long-dir/sub", "folder/file.txt done"]);
        assert!(on_screen(
            &r,
            "/Users/me/a-very-long-dir/subfolder/file.txt"
        ));
        assert!(!on_screen(
            &r,
            "/Users/me/a-very-long-dir/sub/folder/file.txt"
        ));
    }

    #[test]
    fn far_rows_are_not_joined() {
        let mut v = vec!["start/"];
        v.extend(["x"; WRAP_ROWS]);
        v.push("end.txt");
        assert!(!on_screen(&rows(&v), "start/end.txt"));
    }
}
