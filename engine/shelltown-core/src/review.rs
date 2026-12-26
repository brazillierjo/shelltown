//! Review of a session: the files it changed and the checks it ran, built from the messages the engine already holds.
//!
//! Pure and bounded. Nothing here reads a file or runs a command: the input is the tool calls of the transcript (they are
//! hostile text, already neutralised and masked), the output is what `session.changes` returns.
use crate::neutralize::{clip_chars, neutralize_text};
use crate::protocol::*;
use crate::transcript::path_ref;
use std::collections::{HashMap, VecDeque};

/// Files kept in an answer; the others are counted in `files_omitted`.
pub const MAX_FILES: usize = 200;
/// Checks kept in an answer (the most recent).
pub const MAX_CHECKS: usize = 60;
/// Text of the hunks, all files together.
pub const TEXT_BUDGET: usize = 1024 * 1024;
/// Text of the hunks of one file.
pub const FILE_BUDGET: usize = 256 * 1024;
const COMMAND_MAX: usize = 400;
const SUMMARY_MAX: usize = 300;
const TAIL_MAX: usize = 2000;

struct FileAcc {
    path: PathRef,
    created_first: bool,
    deleted: bool,
    renamed: bool,
    added: u64,
    removed: u64,
    edits: u64,
    last_at: u64,
    language: Option<String>,
    hunks: Vec<ReviewHunk>,
    truncated: bool,
}

/// What `session.changes` returns, before the protocol wrapping.
pub struct Review {
    pub files: Vec<ChangedFile>,
    pub checks: Vec<CheckRun>,
    pub files_omitted: u64,
    pub checks_omitted: u64,
}

/// Feed it the messages of a session in order, then `finish`.
#[derive(Default)]
pub struct ReviewBuilder {
    files: Vec<FileAcc>,
    index: HashMap<String, usize>,
    checks: VecDeque<CheckRun>,
    checks_dropped: u64,
}

pub(crate) fn is_edit_tool(name: &str) -> bool {
    matches!(name, "Edit" | "MultiEdit" | "Write" | "NotebookEdit")
}

/// Whether a file tool call created its file: only the tool's answer says so ("File created").
pub(crate) fn was_created(t: &ToolBlock) -> bool {
    t.result
        .as_ref()
        .and_then(|r| r.summary.as_deref())
        .is_some_and(|s| s.starts_with("File created"))
}

/// A piece is a position in the file when it has context lines or does not start at the top: the removed-then-added
/// text of an `Edit` has neither, and its numbers only count inside the piece.
fn hunk_is_positioned(h: &DiffHunk) -> bool {
    h.old_start != 1
        || h.new_start != 1
        || h.lines.iter().any(|l| l.starts_with(' ') || l.is_empty())
}

fn line_bytes(lines: &[String]) -> usize {
    lines.iter().map(|l| l.len() + 1).sum()
}

/// The path of a block, without ever letting an absolute one through.
pub(crate) fn safe_path(p: &PathRef) -> PathRef {
    if p.display.starts_with('/') || p.display.contains("..") {
        path_ref(&p.display, None)
    } else {
        p.clone()
    }
}

impl ReviewBuilder {
    pub fn new() -> Self {
        Self::default()
    }

    /// One message, in the order of the session. Only successful edit tool calls and shell calls count.
    pub fn push(&mut self, m: &Message) {
        for block in &m.blocks {
            let Block::ToolBlock(t) = block else { continue };
            let at = t.ended_at.or(t.started_at).unwrap_or(m.created_at);
            if is_edit_tool(&t.name) {
                if t.status != ToolBlockStatus::Done {
                    continue;
                }
                let created = was_created(t);
                for c in &t.input.blocks {
                    match c {
                        ContentBlock::DiffBlock(d) => self.add_diff(d, at),
                        ContentBlock::CodeBlock(code) if t.name == "Write" => {
                            self.add_write(code, created, at);
                        }
                        _ => {}
                    }
                }
            } else if t.name == "Bash" {
                self.add_check(m, t, at);
            }
        }
    }

    fn file(&mut self, path: &PathRef, at: u64) -> &mut FileAcc {
        let path = safe_path(path);
        let key = format!("{:?}|{}", path.scope, path.display);
        let i = *self.index.entry(key).or_insert_with(|| {
            self.files.push(FileAcc {
                path,
                created_first: false,
                deleted: false,
                renamed: false,
                added: 0,
                removed: 0,
                edits: 0,
                last_at: at,
                language: None,
                hunks: Vec::new(),
                truncated: false,
            });
            self.files.len() - 1
        });
        let f = &mut self.files[i];
        f.last_at = f.last_at.max(at);
        f
    }

    fn add_diff(&mut self, d: &DiffBlock, at: u64) {
        let Some(path) = &d.path else { return };
        let f = self.file(path, at);
        let first = f.edits == 0;
        f.edits += 1;
        match d.change {
            DiffBlockChange::Create => {
                f.created_first |= first;
                f.deleted = false;
            }
            DiffBlockChange::Delete => f.deleted = true,
            DiffBlockChange::Rename => f.renamed = true,
            DiffBlockChange::Modify => {}
        }
        if f.language.is_none() {
            f.language.clone_from(&d.language);
        }
        f.added += d.added;
        f.removed += d.removed;
        f.truncated |= d.truncated;
        let edit = f.edits;
        for h in &d.hunks {
            f.hunks.push(ReviewHunk {
                edit,
                positioned: hunk_is_positioned(h),
                old_start: h.old_start,
                old_lines: h.old_lines,
                new_start: h.new_start,
                new_lines: h.new_lines,
                lines: h.lines.clone(),
            });
        }
    }

    /// A `Write` replaces the whole file: what it wrote is the file, earlier pieces are no longer the change.
    /// The previous content is unknown, so the whole text counts as added.
    fn add_write(&mut self, c: &CodeBlock, created: bool, at: u64) {
        let Some(path) = &c.path else { return };
        let f = self.file(path, at);
        let first = f.edits == 0;
        f.edits += 1;
        f.created_first = if first { created } else { f.created_first };
        f.deleted = false;
        if f.language.is_none() {
            f.language.clone_from(&c.language);
        }
        let lines: Vec<String> = c.text.lines().map(|l| format!("+{l}")).collect();
        let n = lines.len() as u64;
        f.hunks = vec![ReviewHunk {
            edit: f.edits,
            positioned: true,
            old_start: 0,
            old_lines: 0,
            new_start: 1,
            new_lines: n,
            lines,
        }];
        f.added = n;
        f.removed = 0;
        f.truncated = c.truncated;
    }

    fn add_check(&mut self, m: &Message, t: &ToolBlock, at: u64) {
        let command = t
            .input
            .blocks
            .iter()
            .find_map(|b| match b {
                ContentBlock::CodeBlock(c) => Some(c.text.as_str()),
                _ => None,
            })
            .or(t.input.summary.as_deref())
            .unwrap_or("");
        let Some(kind) = check_kind(command) else {
            return;
        };
        let (exit_code, summary, output) = match &t.result {
            Some(r) => (
                r.exit_code,
                r.summary.as_deref(),
                r.blocks.iter().find_map(|b| match b {
                    ContentBlock::CodeBlock(c) => Some(c.text.as_str()),
                    ContentBlock::TextBlock(x) => Some(x.text.as_str()),
                    _ => None,
                }),
            ),
            None => (None, None, None),
        };
        let outcome = match t.status {
            ToolBlockStatus::Done if exit_code.is_none_or(|c| c == 0) => CheckRunOutcome::Passed,
            ToolBlockStatus::Done | ToolBlockStatus::Failed => CheckRunOutcome::Failed,
            ToolBlockStatus::Denied => CheckRunOutcome::Denied,
            ToolBlockStatus::Interrupted => CheckRunOutcome::Interrupted,
            ToolBlockStatus::Pending | ToolBlockStatus::Running => CheckRunOutcome::NoResult,
        };
        let tail = output
            .map(|o| tail_lines(&neutralize_text(o), TAIL_MAX))
            .filter(|o| !o.trim().is_empty());
        if self.checks.len() == MAX_CHECKS {
            self.checks.pop_front();
            self.checks_dropped += 1;
        }
        self.checks.push_back(CheckRun {
            message_id: m.id.clone(),
            command: clip_chars(command, COMMAND_MAX).to_string(),
            kind,
            outcome,
            exit_code,
            at: t.started_at.or(Some(at)),
            duration_ms: t.duration_ms,
            summary: summary.map(|s| clip_chars(s, SUMMARY_MAX).to_string()),
            tail,
        });
    }

    pub fn finish(self) -> Review {
        let total_files = self.files.len();
        let mut sizes: Vec<(usize, usize)> = self
            .files
            .iter()
            .enumerate()
            .map(|(i, f)| (i, f.hunks.iter().map(|h| line_bytes(&h.lines)).sum()))
            .collect();
        let mut files = self.files;
        // The files that fit the budget are the small ones first: one huge file must not hide the others.
        sizes.sort_by_key(|(_, bytes)| *bytes);
        let mut spent = 0usize;
        for (i, bytes) in sizes {
            let f = &mut files[i];
            if bytes > FILE_BUDGET || spent + bytes > TEXT_BUDGET {
                f.hunks.clear();
                f.truncated = true;
            } else {
                spent += bytes;
            }
        }
        let files: Vec<ChangedFile> = files
            .into_iter()
            .take(MAX_FILES)
            .map(|f| ChangedFile {
                change: if f.deleted {
                    ChangedFileChange::Delete
                } else if f.created_first {
                    ChangedFileChange::Create
                } else if f.renamed {
                    ChangedFileChange::Rename
                } else {
                    ChangedFileChange::Modify
                },
                path: f.path,
                added: f.added,
                removed: f.removed,
                edits: f.edits,
                last_at: f.last_at,
                language: f.language,
                hunks: f.hunks,
                truncated: f.truncated,
            })
            .collect();
        Review {
            files_omitted: total_files.saturating_sub(files.len()) as u64,
            files,
            checks: self.checks.into(),
            checks_omitted: self.checks_dropped,
        }
    }
}

/// The end of an output, cut at a line start when possible.
fn tail_lines(text: &str, max_chars: usize) -> String {
    let total = text.chars().count();
    if total <= max_chars {
        return text.trim_end().to_string();
    }
    let skip = total - max_chars;
    let start = text.char_indices().nth(skip).map_or(0, |(i, _)| i);
    let cut = &text[start..];
    let cut = cut.find('\n').map_or(cut, |n| &cut[n + 1..]);
    cut.trim_end().to_string()
}

// --- Which commands look like checks ------------------------------------------------------------------------------------

const PRIORITY: [CheckRunKind; 5] = [
    CheckRunKind::Test,
    CheckRunKind::Types,
    CheckRunKind::Lint,
    CheckRunKind::Build,
    CheckRunKind::Format,
];

/// The kind of check a shell command looks like, from the program and its arguments only (never from words inside quotes
/// or arguments of another program). A compound command has the strongest kind of its parts: tests, types, lint, build, format.
pub fn check_kind(command: &str) -> Option<CheckRunKind> {
    let found: Vec<CheckRunKind> = strip_quotes(command)
        .split(['\n', ';', '|', '&'])
        .filter_map(segment_kind)
        .collect();
    PRIORITY.into_iter().find(|k| found.contains(k))
}

/// The command without the text inside quotes: a word in a commit message or an `echo` is not a program.
fn strip_quotes(command: &str) -> String {
    let mut out = String::with_capacity(command.len());
    let mut quote: Option<char> = None;
    for c in command.chars() {
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => {}
            None if c == '"' || c == '\'' => quote = Some(c),
            None => out.push(c),
        }
    }
    out
}

fn base(token: &str) -> &str {
    token
        .trim_matches(['"', '\''])
        .rsplit('/')
        .next()
        .unwrap_or(token)
}

fn script_kind(name: &str) -> Option<CheckRunKind> {
    let n = name.to_ascii_lowercase();
    let stem = n.rsplit_once('.').map_or(n.as_str(), |(s, ext)| {
        if matches!(ext, "sh" | "mjs" | "js" | "ts" | "py" | "rb") {
            s
        } else {
            n.as_str()
        }
    });
    let word = |w: &str| stem.split([':', '-', '_', '.']).any(|p| p == w);
    if word("test") || word("tests") || word("unit") || word("e2e") || word("spec") || stem == "ci"
    {
        Some(CheckRunKind::Test)
    } else if word("typecheck") || word("types") || word("tsc") || stem == "type-check" {
        Some(CheckRunKind::Types)
    } else if word("lint") || word("knip") || word("check") || word("verify") {
        Some(CheckRunKind::Lint)
    } else if word("build") || word("compile") {
        Some(CheckRunKind::Build)
    } else if word("format") || word("fmt") || word("prettier") {
        Some(CheckRunKind::Format)
    } else {
        None
    }
}

fn segment_kind(segment: &str) -> Option<CheckRunKind> {
    let mut tokens: Vec<&str> = segment.split_whitespace().collect();
    // Leading `VAR=value`, `time`, `env`…: the program is the next word.
    while let Some(first) = tokens.first() {
        let assignment = first.contains('=') && !first.starts_with(['/', '.', '-']);
        if assignment
            || matches!(
                *first,
                "time" | "env" | "sudo" | "nohup" | "exec" | "command" | "bundle"
            )
        {
            tokens.remove(0);
        } else {
            break;
        }
    }
    let (prog, args) = tokens.split_first()?;
    let prog = base(prog);
    let positional: Vec<&str> = args
        .iter()
        .copied()
        .filter(|a| !a.starts_with('-'))
        .collect();
    let has = |flag: &str| args.contains(&flag);
    let first = positional.first().copied();
    match prog {
        "npm" | "pnpm" | "yarn" | "bun" => match first? {
            "test" | "t" | "tst" => Some(CheckRunKind::Test),
            "run" | "run-script" | "x" => script_kind(positional.get(1)?),
            other => script_kind(other),
        },
        "npx" | "pnpx" | "bunx" | "dlx" => segment_kind(&args.join(" ")),
        "cargo" => match positional.iter().find(|a| !a.starts_with('+'))? {
            &"test" | &"nextest" => Some(CheckRunKind::Test),
            &"clippy" => Some(CheckRunKind::Lint),
            &"check" => Some(CheckRunKind::Types),
            &"build" | &"b" => Some(CheckRunKind::Build),
            &"fmt" if has("--check") => Some(CheckRunKind::Format),
            _ => None,
        },
        "pytest" | "py.test" | "jest" | "vitest" | "mocha" | "ava" | "phpunit" | "rspec"
        | "bats" | "tox" | "nox" => Some(CheckRunKind::Test),
        "python" | "python3" => {
            let at = args.iter().position(|a| *a == "-m")?;
            match *args.get(at + 1)? {
                "pytest" | "unittest" | "nose" => Some(CheckRunKind::Test),
                "mypy" | "pyright" => Some(CheckRunKind::Types),
                "ruff" | "flake8" | "pylint" => Some(CheckRunKind::Lint),
                "black" | "isort" if has("--check") => Some(CheckRunKind::Format),
                _ => None,
            }
        }
        "go" => match first? {
            "test" => Some(CheckRunKind::Test),
            "vet" => Some(CheckRunKind::Lint),
            "build" => Some(CheckRunKind::Build),
            _ => None,
        },
        "swift" | "dotnet" | "deno" | "gradle" | "gradlew" | "mvn" | "mix" | "rake" => match first?
        {
            "test" => Some(CheckRunKind::Test),
            "lint" => Some(CheckRunKind::Lint),
            "check" if prog == "deno" => Some(CheckRunKind::Types),
            "check" => Some(CheckRunKind::Test),
            "build" | "assemble" | "compile" => Some(CheckRunKind::Build),
            _ => None,
        },
        "xcodebuild" => {
            if positional
                .iter()
                .any(|a| matches!(*a, "test" | "test-without-building"))
            {
                Some(CheckRunKind::Test)
            } else if positional.contains(&"build") || positional.is_empty() {
                Some(CheckRunKind::Build)
            } else {
                None
            }
        }
        "make" | "just" | "task" | "ninja" => script_kind(first?),
        "tsc" | "mypy" | "pyright" | "flow" => Some(CheckRunKind::Types),
        "eslint" | "biome" | "ruff" | "flake8" | "pylint" | "swiftlint" | "rubocop"
        | "golangci-lint" | "shellcheck" | "stylelint" | "knip" => Some(CheckRunKind::Lint),
        "prettier" | "black" | "swiftformat" | "rustfmt" | "gofmt" | "dprint"
            if has("--check") || has("--lint") || has("-l") || has("-c") =>
        {
            Some(CheckRunKind::Format)
        }
        "node" if has("--test") => Some(CheckRunKind::Test),
        "bash" | "sh" | "zsh" | "node" | "ruby" => script_kind(base(first?)),
        other => script_kind(other)
            .filter(|_| prog.contains('.') || args.is_empty() || prog.starts_with("run")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tool(
        name: &str,
        status: ToolBlockStatus,
        blocks: Vec<ContentBlock>,
        result: Option<ToolBlockResult>,
    ) -> ToolBlock {
        ToolBlock {
            kind: Default::default(),
            tool_use_id: Some("t".into()),
            tool_id: None,
            label: crate::label::LocalText::tool(name),
            icon: crate::tools::classify_tool(name).icon,
            mcp_server: None,
            name: name.into(),
            status,
            started_at: Some(10),
            ended_at: Some(20),
            duration_ms: Some(10),
            output_timing: ToolBlockOutputTiming::FinalOnly,
            input: ToolBlockInput {
                summary: None,
                blocks,
            },
            result,
        }
    }

    fn message(n: u64, t: ToolBlock) -> Message {
        Message {
            id: format!("msg_{n}"),
            session_id: "ses_1".into(),
            rev: n,
            ordinal: n,
            role: MessageRole::Assistant,
            origin: MessageOrigin::Model,
            author: MessageAuthor {
                kind: MessageAuthorKind::Agent,
                principal_id: None,
                label: None,
            },
            subagent_id: None,
            created_at: n * 100,
            completed_at: Some(n * 100),
            status: MessageStatus::Complete,
            delivery: None,
            model: None,
            usage: None,
            redactions: 0,
            blocks: vec![Block::ToolBlock(t)],
        }
    }

    fn pref(p: &str) -> PathRef {
        PathRef {
            display: p.into(),
            scope: PathRefScope::Project,
            ref_: None,
        }
    }

    fn edit_block(path: &str, old: &[&str], new: &[&str]) -> ContentBlock {
        let mut lines: Vec<String> = old.iter().map(|l| format!("-{l}")).collect();
        lines.extend(new.iter().map(|l| format!("+{l}")));
        ContentBlock::DiffBlock(DiffBlock {
            kind: LitDiff,
            path: Some(pref(path)),
            change: DiffBlockChange::Modify,
            language: Some("rust".into()),
            added: new.len() as u64,
            removed: old.len() as u64,
            binary: false,
            hunks: vec![DiffHunk {
                old_start: 1,
                old_lines: old.len() as u64,
                new_start: 1,
                new_lines: new.len() as u64,
                lines,
            }],
            truncated: false,
            full_media: None,
        })
    }

    fn write_block(path: &str, text: &str) -> ContentBlock {
        ContentBlock::CodeBlock(CodeBlock {
            kind: Default::default(),
            language: None,
            text: text.into(),
            path: Some(pref(path)),
            truncated: false,
            full_media: None,
        })
    }

    fn bash(cmd: &str, status: ToolBlockStatus, exit: Option<i64>, out: &str) -> ToolBlock {
        let result = (status != ToolBlockStatus::Running).then(|| ToolBlockResult {
            is_error: status == ToolBlockStatus::Failed,
            summary: Some(out.lines().next().unwrap_or("").into()),
            exit_code: exit,
            interrupted: status == ToolBlockStatus::Interrupted,
            blocks: vec![ContentBlock::CodeBlock(CodeBlock {
                kind: Default::default(),
                language: None,
                text: out.into(),
                path: None,
                truncated: false,
                full_media: None,
            })],
            truncated: false,
            full_media: None,
        });
        tool(
            "Bash",
            status,
            vec![ContentBlock::CodeBlock(CodeBlock {
                kind: Default::default(),
                language: Some("bash".into()),
                text: cmd.into(),
                path: None,
                truncated: false,
                full_media: None,
            })],
            result,
        )
    }

    fn run(messages: Vec<Message>) -> Review {
        let mut b = ReviewBuilder::new();
        for m in &messages {
            b.push(m);
        }
        b.finish()
    }

    #[test]
    fn successive_edits_of_a_file_stay_in_order_in_one_entry() {
        let r = run(vec![
            message(
                1,
                tool(
                    "Edit",
                    ToolBlockStatus::Done,
                    vec![edit_block("src/a.rs", &["one"], &["uno", "dos"])],
                    None,
                ),
            ),
            message(
                2,
                tool(
                    "Edit",
                    ToolBlockStatus::Done,
                    vec![edit_block("src/b.rs", &[], &["b"])],
                    None,
                ),
            ),
            message(
                3,
                tool(
                    "Edit",
                    ToolBlockStatus::Done,
                    vec![edit_block("src/a.rs", &["x", "y"], &["z"])],
                    None,
                ),
            ),
        ]);
        assert_eq!(r.files.len(), 2);
        let a = &r.files[0];
        assert_eq!(a.path.display, "src/a.rs");
        assert_eq!((a.added, a.removed, a.edits), (3, 3, 2));
        assert_eq!(
            a.hunks.iter().map(|h| h.edit).collect::<Vec<_>>(),
            vec![1, 2]
        );
        assert_eq!(a.hunks[1].lines, vec!["-x", "-y", "+z"]);
        assert_eq!(a.last_at, 20);
        assert!(
            !a.hunks[0].positioned,
            "an edit known only by its text has no file positions"
        );
    }

    #[test]
    fn a_write_after_edits_is_the_whole_file_and_a_created_file_says_so() {
        let created = ToolBlockResult {
            is_error: false,
            summary: Some("File created successfully at: src/new.rs".into()),
            exit_code: None,
            interrupted: false,
            blocks: vec![],
            truncated: false,
            full_media: None,
        };
        let r = run(vec![
            message(
                1,
                tool(
                    "Edit",
                    ToolBlockStatus::Done,
                    vec![edit_block("src/a.rs", &["old"], &["new"])],
                    None,
                ),
            ),
            message(
                2,
                tool(
                    "Write",
                    ToolBlockStatus::Done,
                    vec![write_block("src/a.rs", "l1\nl2\nl3")],
                    None,
                ),
            ),
            message(
                3,
                tool(
                    "Edit",
                    ToolBlockStatus::Done,
                    vec![edit_block("src/a.rs", &["l2"], &["L2"])],
                    None,
                ),
            ),
            message(
                4,
                tool(
                    "Write",
                    ToolBlockStatus::Done,
                    vec![write_block("src/new.rs", "fn main() {}\n")],
                    Some(created),
                ),
            ),
        ]);
        let a = &r.files[0];
        assert_eq!(a.change, ChangedFileChange::Modify);
        assert_eq!(a.edits, 3);
        assert_eq!(
            a.hunks.len(),
            2,
            "the write replaced the first edit, the last edit follows it"
        );
        assert_eq!(a.hunks[0].lines, vec!["+l1", "+l2", "+l3"]);
        assert!(a.hunks[0].positioned && a.hunks[0].new_start == 1);
        assert_eq!((a.added, a.removed), (4, 1));
        assert_eq!(r.files[1].change, ChangedFileChange::Create);
    }

    #[test]
    fn failed_denied_and_unfinished_edits_do_not_count() {
        let r = run(vec![
            message(
                1,
                tool(
                    "Edit",
                    ToolBlockStatus::Failed,
                    vec![edit_block("a.rs", &["x"], &["y"])],
                    None,
                ),
            ),
            message(
                2,
                tool(
                    "Edit",
                    ToolBlockStatus::Denied,
                    vec![edit_block("b.rs", &["x"], &["y"])],
                    None,
                ),
            ),
            message(
                3,
                tool(
                    "Write",
                    ToolBlockStatus::Running,
                    vec![write_block("c.rs", "x")],
                    None,
                ),
            ),
            message(4, tool("Read", ToolBlockStatus::Done, vec![], None)),
        ]);
        assert!(r.files.is_empty());
    }

    #[test]
    fn an_absolute_path_never_comes_out() {
        let r = run(vec![message(
            1,
            tool(
                "Edit",
                ToolBlockStatus::Done,
                vec![edit_block("/Users/someone/secret/app.rs", &["a"], &["b"])],
                None,
            ),
        )]);
        assert_eq!(r.files[0].path.display, "…/secret/app.rs");
        assert_eq!(r.files[0].path.scope, PathRefScope::External);
    }

    #[test]
    fn text_stays_text_and_the_budget_keeps_small_files() {
        let hostile = "<img src=x onerror=alert(1)> \u{202e} \u{1b}[31m";
        let r = run(vec![message(
            1,
            tool(
                "Edit",
                ToolBlockStatus::Done,
                vec![edit_block("a.html", &[], &[hostile])],
                None,
            ),
        )]);
        assert_eq!(
            r.files[0].hunks[0].lines[0],
            format!("+{hostile}"),
            "the engine does not rewrite what the chat already neutralised"
        );

        let big = "x".repeat(300);
        let lines: Vec<&str> = (0..1000).map(|_| big.as_str()).collect();
        let r = run(vec![
            message(
                1,
                tool(
                    "Write",
                    ToolBlockStatus::Done,
                    vec![write_block("big.txt", &lines.join("\n"))],
                    None,
                ),
            ),
            message(
                2,
                tool(
                    "Edit",
                    ToolBlockStatus::Done,
                    vec![edit_block("small.txt", &["a"], &["b"])],
                    None,
                ),
            ),
        ]);
        assert!(
            r.files[0].hunks.is_empty() && r.files[0].truncated,
            "past the per-file budget: counts only"
        );
        assert_eq!(r.files[0].added, 1000);
        assert_eq!(r.files[1].hunks.len(), 1);
    }

    #[test]
    fn the_number_of_files_and_checks_is_bounded() {
        let mut messages = Vec::new();
        for i in 0..(MAX_FILES + 5) {
            messages.push(message(
                i as u64,
                tool(
                    "Edit",
                    ToolBlockStatus::Done,
                    vec![edit_block(&format!("f{i}.rs"), &[], &["x"])],
                    None,
                ),
            ));
        }
        for i in 0..(MAX_CHECKS + 3) {
            messages.push(message(
                1000 + i as u64,
                bash(
                    &format!("cargo test --{i}"),
                    ToolBlockStatus::Done,
                    Some(0),
                    "ok",
                ),
            ));
        }
        let r = run(messages);
        assert_eq!((r.files.len(), r.files_omitted), (MAX_FILES, 5));
        assert_eq!((r.checks.len(), r.checks_omitted), (MAX_CHECKS, 3));
        assert_eq!(
            r.checks[0].command, "cargo test --3",
            "the oldest ones are the ones dropped"
        );
    }

    #[test]
    fn checks_are_told_apart_by_what_the_tool_result_said() {
        let r = run(vec![
            message(
                1,
                bash(
                    "cargo test -p core",
                    ToolBlockStatus::Done,
                    Some(0),
                    "test result: ok. 4 passed",
                ),
            ),
            message(
                2,
                bash(
                    "npm run lint",
                    ToolBlockStatus::Failed,
                    Some(1),
                    "Exit code 1\n3 problems",
                ),
            ),
            message(3, bash("npm test", ToolBlockStatus::Running, None, "")),
            message(
                4,
                bash("tsc --noEmit", ToolBlockStatus::Denied, None, "refused"),
            ),
            message(5, bash("pytest -x", ToolBlockStatus::Interrupted, None, "")),
            message(6, bash("ls -la", ToolBlockStatus::Done, Some(0), "total 0")),
            message(
                7,
                bash(
                    "git commit -m \"fix the tests\"",
                    ToolBlockStatus::Done,
                    Some(0),
                    "[main 1]",
                ),
            ),
        ]);
        let o: Vec<_> = r.checks.iter().map(|c| (c.kind, c.outcome)).collect();
        assert_eq!(
            o,
            vec![
                (CheckRunKind::Test, CheckRunOutcome::Passed),
                (CheckRunKind::Lint, CheckRunOutcome::Failed),
                (CheckRunKind::Test, CheckRunOutcome::NoResult),
                (CheckRunKind::Types, CheckRunOutcome::Denied),
                (CheckRunKind::Test, CheckRunOutcome::Interrupted),
            ],
            "ls and a commit message that mentions tests are not checks"
        );
        assert_eq!(r.checks[1].exit_code, Some(1));
        assert_eq!(r.checks[1].tail.as_deref(), Some("Exit code 1\n3 problems"));
        assert!(
            r.checks[2].tail.is_none() && r.checks[2].exit_code.is_none(),
            "no result: nothing invented"
        );
    }

    #[test]
    fn a_zero_status_with_a_non_zero_exit_code_is_a_failure() {
        let r = run(vec![message(
            1,
            bash("make test", ToolBlockStatus::Done, Some(2), "boom"),
        )]);
        assert_eq!(r.checks[0].outcome, CheckRunOutcome::Failed);
    }

    #[test]
    fn commands_that_look_like_checks() {
        use CheckRunKind::*;
        let table: &[(&str, Option<CheckRunKind>)] = &[
            ("npm test", Some(Test)),
            ("npm run test:unit -- --watch=false", Some(Test)),
            ("pnpm lint", Some(Lint)),
            ("yarn typecheck", Some(Types)),
            ("npm run build", Some(Build)),
            (
                "cd web && npm run typecheck && npm run knip && npm test",
                Some(Test),
            ),
            (
                "export PATH=/x:$PATH && cargo clippy --all-targets",
                Some(Lint),
            ),
            ("cargo +nightly fmt --check", Some(Format)),
            ("cargo fmt", None),
            ("cargo build --release", Some(Build)),
            ("RUST_LOG=debug cargo test -p a", Some(Test)),
            ("npx vitest run", Some(Test)),
            ("python3 -m pytest tests/", Some(Test)),
            ("go test ./...", Some(Test)),
            ("swift test", Some(Test)),
            ("xcodebuild -scheme App test", Some(Test)),
            ("tests/host/run-unit.sh", Some(Test)),
            ("node shared/protocol/check.mjs", Some(Lint)),
            ("bash scripts/verify.sh", Some(Lint)),
            ("prettier --check src", Some(Format)),
            ("prettier --write src", None),
            ("echo \"npm test\"", None),
            ("git commit -m \"fix && npm test\"", None),
            ("grep -rn test src", None),
            ("git log --oneline", None),
            ("npm install", None),
            ("", None),
        ];
        for (cmd, want) in table {
            assert_eq!(check_kind(cmd), *want, "{cmd}");
        }
    }
}
