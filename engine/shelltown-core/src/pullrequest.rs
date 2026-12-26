//! Pull requests (issue #38, decision 0024): the addresses a session printed, and the defensive reading of `gh pr view`.
//!
//! Pure and bounded. Nothing here runs a command, opens a file or touches the network:
//! - **Addresses** come out of the results of `gh` and `git push` commands in the transcript the engine already holds (hostile
//!   text). Only `https://github.com/<owner>/<repo>/pull/<n>` and `https://github.com/<owner>/<repo>/pull/new/<branch>` are
//!   accepted, each part by its own charset. What leaves this module is the parts, never a string taken from the text: the
//!   address to open is rebuilt by [`Parts::url`].
//! - **`gh` output** is parsed with `serde_json` into bounded structures. Every string is neutralised, secrets are masked and
//!   lengths and counts are capped, because everything in it was written by whoever can comment on GitHub.
use crate::neutralize::{clip_chars, mask_secrets, neutralize_line, neutralize_text};
use crate::protocol::*;
use serde_json::Value;

/// Addresses kept in an answer.
pub const MAX_LINKS: usize = 20;
/// Addresses read in one tool result.
const MAX_PER_RESULT: usize = 16;
/// Text of one tool result that is searched, in bytes.
const SCAN_BYTES: usize = 256 * 1024;
pub const MAX_NUMBER: u64 = 999_999_999;
pub const MAX_CHECKS: usize = 100;
pub const MAX_COMMENTS: usize = 50;
pub const BODY_MAX: usize = 4000;
const NAME_MAX: usize = 200;
const TITLE_MAX: usize = 300;
const LOGIN_MAX: usize = 80;
const HOST: &str = "https://github.com/";

/// What an address says, validated.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    Pull(u64),
    New(String),
}

/// An address by its parts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Parts {
    pub owner: String,
    pub repo: String,
    pub target: Target,
}

/// A GitHub login: 1 to 39 characters of `[A-Za-z0-9-]`, not starting with a hyphen.
pub fn valid_owner(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 39
        && !s.starts_with('-')
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

/// A repository name: 1 to 100 characters of `[A-Za-z0-9._-]`, neither `.` nor `..`.
pub fn valid_repo(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 100
        && s != "."
        && s != ".."
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

/// A branch of a "create a pull request" address: `[A-Za-z0-9._/-]`, 200 characters, no empty segment, no segment made of dots,
/// not starting or ending with `/`, not ending with `.lock`.
pub fn valid_branch(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 200
        && !s.ends_with(".lock")
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b'/'))
        && s.split('/')
            .all(|seg| !seg.is_empty() && !seg.bytes().all(|b| b == b'.'))
}

/// A number the way GitHub counts: 1 to 999,999,999.
pub fn valid_number(n: u64) -> bool {
    (1..=MAX_NUMBER).contains(&n)
}

impl Parts {
    /// The address, rebuilt from validated parts. `None` if a part does not pass (a client can never get an address built
    /// from text it supplied).
    pub fn url(&self) -> Option<String> {
        if !valid_owner(&self.owner) || !valid_repo(&self.repo) {
            return None;
        }
        match &self.target {
            Target::Pull(n) if valid_number(*n) => {
                Some(format!("{HOST}{}/{}/pull/{n}", self.owner, self.repo))
            }
            Target::New(b) if valid_branch(b) => {
                Some(format!("{HOST}{}/{}/pull/new/{b}", self.owner, self.repo))
            }
            _ => None,
        }
    }

    fn same_repo(&self, other: &Parts) -> bool {
        self.owner.eq_ignore_ascii_case(&other.owner) && self.repo.eq_ignore_ascii_case(&other.repo)
    }

    fn same(&self, other: &Parts) -> bool {
        self.same_repo(other) && self.target == other.target
    }
}

/// The text up to the first character that cannot be part of a path segment.
fn segment(s: &str) -> (&str, &str) {
    let end = s
        .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-')))
        .unwrap_or(s.len());
    s.split_at(end)
}

/// One address read at the start of `rest` (the text after `https://github.com/`).
fn read_one(rest: &str) -> Option<Parts> {
    let (owner, rest) = segment(rest);
    let rest = rest.strip_prefix('/')?;
    let (repo, rest) = segment(rest);
    let rest = rest.strip_prefix("/pull/")?;
    if !valid_owner(owner) || !valid_repo(repo) {
        return None;
    }
    if let Some(branch_text) = rest.strip_prefix("new/") {
        let end = branch_text
            .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '/')))
            .unwrap_or(branch_text.len());
        let (branch, after) = branch_text.split_at(end);
        // A branch followed by something else that sticks to it (`%`, `~`…) is not one we understand.
        if after.starts_with(['%', '~', '^', ':', '@']) {
            return None;
        }
        let branch = branch.trim_end_matches(['.', '/']);
        return valid_branch(branch).then(|| Parts {
            owner: owner.to_string(),
            repo: repo.to_string(),
            target: Target::New(branch.to_string()),
        });
    }
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    if digits == 0 || digits > 9 {
        return None;
    }
    // `pull/12abc`, `pull/12-x`, `pull/12%2f`: not a number we can vouch for.
    if rest[digits..]
        .starts_with(|c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '%'))
    {
        return None;
    }
    let number: u64 = rest[..digits].parse().ok()?;
    valid_number(number).then(|| Parts {
        owner: owner.to_string(),
        repo: repo.to_string(),
        target: Target::Pull(number),
    })
}

/// Every address in a text, in order. `https://github.com/` is searched as such: `https://github.com.evil/…`,
/// `https://github.com@evil/…`, `http://…` and other hosts never match.
pub fn find_addresses(text: &str) -> Vec<Parts> {
    let text = &text[..text.floor_char_boundary(SCAN_BYTES)];
    let mut out = Vec::new();
    for (at, _) in text.match_indices(HOST) {
        if let Some(p) = read_one(&text[at + HOST.len()..]) {
            out.push(p);
            if out.len() >= MAX_PER_RESULT {
                break;
            }
        }
    }
    out
}

/// Does the command look like one that talks to GitHub: a `gh` program anywhere, or `git push`? Only the results of such
/// commands are searched (a file read or a web page may quote any pull request).
pub fn is_github_command(command: &str) -> bool {
    fn program(t: &str) -> &str {
        t.rsplit('/').next().unwrap_or(t)
    }
    let tokens: Vec<&str> = command
        .split(|c: char| {
            c.is_whitespace() || matches!(c, ';' | '&' | '|' | '(' | ')' | '"' | '\'' | '`')
        })
        .filter(|t| !t.is_empty())
        .collect();
    tokens.iter().enumerate().any(|(i, t)| {
        let name = program(t);
        name == "gh" || (name == "git" && git_subcommand(&tokens[i + 1..]) == Some("push"))
    })
}

/// The subcommand of a `git` command line: the first word that is not an option (or the value of `-C` / `-c`).
fn git_subcommand<'a>(tokens: &[&'a str]) -> Option<&'a str> {
    let mut i = 0;
    while let Some(t) = tokens.get(i) {
        if matches!(*t, "-C" | "-c" | "--git-dir" | "--work-tree") {
            i += 2;
        } else if t.starts_with('-') {
            i += 1;
        } else {
            return Some(t);
        }
    }
    None
}

/// Collects the addresses of a session, message by message.
#[derive(Default)]
pub struct LinkBuilder {
    seen: Vec<(Parts, u64)>,
}

impl LinkBuilder {
    pub fn new() -> Self {
        Self::default()
    }

    /// One message, in the order of the session: the result of a `Bash` call that talks to GitHub.
    pub fn push(&mut self, m: &Message) {
        for block in &m.blocks {
            let Block::ToolBlock(t) = block else { continue };
            if t.name != "Bash" {
                continue;
            }
            let Some(result) = &t.result else { continue };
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
            if !is_github_command(command) {
                continue;
            }
            let at = t.ended_at.or(t.started_at).unwrap_or(m.created_at);
            let mut texts: Vec<&str> = result.summary.iter().map(String::as_str).collect();
            for b in &result.blocks {
                match b {
                    ContentBlock::CodeBlock(c) => texts.push(&c.text),
                    ContentBlock::TextBlock(x) => texts.push(&x.text),
                    _ => {}
                }
            }
            for text in texts {
                for parts in find_addresses(text) {
                    self.note(parts, at);
                }
            }
        }
    }

    fn note(&mut self, parts: Parts, at: u64) {
        if let Some(i) = self.seen.iter().position(|(p, _)| p.same(&parts)) {
            self.seen.remove(i);
        }
        self.seen.push((parts, at));
        // The list stays small whatever the session printed.
        if self.seen.len() > MAX_LINKS * 4 {
            self.seen.remove(0);
        }
    }

    /// Existing pull requests first, then the "create" addresses of repositories that have none; most recent first in each.
    pub fn finish(self) -> Vec<PullRequestLink> {
        let pulls: Vec<&(Parts, u64)> = self
            .seen
            .iter()
            .filter(|(p, _)| matches!(p.target, Target::Pull(_)))
            .collect();
        let link = |(p, at): &(Parts, u64)| PullRequestLink {
            kind: match p.target {
                Target::Pull(_) => PullRequestLinkKind::Pull,
                Target::New(_) => PullRequestLinkKind::New,
            },
            owner: p.owner.clone(),
            repo: p.repo.clone(),
            number: match p.target {
                Target::Pull(n) => Some(n),
                Target::New(_) => None,
            },
            branch: match &p.target {
                Target::New(b) => Some(b.clone()),
                Target::Pull(_) => None,
            },
            last_at: *at,
        };
        let mut out: Vec<PullRequestLink> = pulls.iter().rev().map(|x| link(x)).collect();
        out.extend(
            self.seen
                .iter()
                .rev()
                .filter(|(p, _)| {
                    matches!(p.target, Target::New(_)) && !pulls.iter().any(|(q, _)| q.same_repo(p))
                })
                .map(link),
        );
        out.truncate(MAX_LINKS);
        out
    }
}

/// Does the session's list hold this address (what a client names must be something the session printed)?
pub fn is_listed(links: &[PullRequestLink], parts: &Parts) -> bool {
    links.iter().any(|l| {
        l.owner.eq_ignore_ascii_case(&parts.owner)
            && l.repo.eq_ignore_ascii_case(&parts.repo)
            && match &parts.target {
                Target::Pull(n) => l.kind == PullRequestLinkKind::Pull && l.number == Some(*n),
                Target::New(b) => {
                    l.kind == PullRequestLinkKind::New && l.branch.as_deref() == Some(b)
                }
            }
    })
}

// ---- `gh pr view --json …` ----------------------------------------------------------------------------------------

/// The fields asked of `gh pr view`, in the order of the command line.
pub const GH_FIELDS: &str =
    "state,isDraft,title,reviewDecision,statusCheckRollup,reviews,comments,mergeable,url,number";

/// A string field, upper-cased: the enums of GitHub's answers are compared in one case.
fn word(v: &Value, key: &str) -> String {
    v.get(key)
        .and_then(Value::as_str)
        .map(str::to_ascii_uppercase)
        .unwrap_or_default()
}

fn text_of(v: &Value, key: &str) -> Option<String> {
    v.get(key).and_then(Value::as_str).map(str::to_string)
}

fn login(v: &Value) -> String {
    v.get("author")
        .and_then(|a| a.get("login"))
        .and_then(Value::as_str)
        .map(|s| neutralize_line(s, LOGIN_MAX))
        .unwrap_or_default()
}

fn body_of(v: &Value, key: &str) -> (String, bool) {
    let raw = v.get(key).and_then(Value::as_str).unwrap_or("");
    // The cut comes first so that a huge text is not cleaned in full; the masking runs on what is kept.
    let cut = raw.chars().count() > BODY_MAX;
    let kept = neutralize_text(clip_chars(raw, BODY_MAX));
    let masked = mask_secrets(&kept).text;
    (clip_chars(masked.trim(), BODY_MAX).to_string(), cut)
}

fn time(v: &Value, key: &str) -> Option<u64> {
    v.get(key)
        .and_then(Value::as_str)
        .and_then(crate::transcript::parse_timestamp_ms)
}

fn check_status(entry: &Value) -> PullRequestCheckStatus {
    // `CheckRun` has `status` + `conclusion`; `StatusContext` has `state`.
    let verdict = |w: &str| match w {
        "SUCCESS" => Some(PullRequestCheckStatus::Passed),
        "FAILURE" | "ERROR" | "TIMED_OUT" | "STARTUP_FAILURE" | "ACTION_REQUIRED" => {
            Some(PullRequestCheckStatus::Failed)
        }
        "NEUTRAL" | "SKIPPED" | "CANCELLED" | "STALE" => Some(PullRequestCheckStatus::Skipped),
        "PENDING" | "EXPECTED" | "QUEUED" | "IN_PROGRESS" | "WAITING" | "REQUESTED" => {
            Some(PullRequestCheckStatus::Pending)
        }
        _ => None,
    };
    let status = word(entry, "status");
    verdict(&word(entry, "conclusion"))
        .or_else(|| verdict(&word(entry, "state")))
        // A run that is not complete has no conclusion yet.
        .or_else(|| (status != "COMPLETED").then(|| verdict(&status)).flatten())
        .unwrap_or(PullRequestCheckStatus::Pending)
}

fn review_state(entry: &Value) -> PullRequestCommentReviewState {
    match word(entry, "state").as_str() {
        "APPROVED" => PullRequestCommentReviewState::Approved,
        "CHANGES_REQUESTED" => PullRequestCommentReviewState::ChangesRequested,
        "DISMISSED" => PullRequestCommentReviewState::Dismissed,
        "PENDING" => PullRequestCommentReviewState::Pending,
        _ => PullRequestCommentReviewState::Commented,
    }
}

/// A review or a comment, before the bounds.
struct Entry {
    at: Option<u64>,
    review: Option<PullRequestCommentReviewState>,
    author: String,
    body: String,
    truncated: bool,
}

/// Reviews (`reviews`, with a state) or comments (`comments`): the entries that say something, bounded at 500 read.
/// Comments GitHub minimised (spam, abuse, off-topic, outdated) are not shown; a plain review without text says nothing
/// (its inline comments are not in this answer).
fn entries<'a>(
    v: &'a Value,
    key: &'a str,
    time_key: &'a str,
    reviews: bool,
) -> impl Iterator<Item = Entry> + 'a {
    v.get(key)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|e| e.is_object() && e.get("isMinimized").and_then(Value::as_bool) != Some(true))
        .take(500)
        .filter_map(move |e| {
            let (body, truncated) = body_of(e, "body");
            let review = reviews.then(|| review_state(e));
            let silent = body.is_empty()
                && review.is_none_or(|r| r == PullRequestCommentReviewState::Commented);
            (!silent).then(|| Entry {
                at: time(e, time_key),
                review,
                author: login(e),
                body,
                truncated,
            })
        })
}

/// Reads the output of `gh pr view --json …` for pull request `number`. Anything else than an object that names that pull
/// request on `github.com` is refused (`None`); every text is neutralised and bounded, counts are capped.
pub fn parse_view(bytes: &[u8], number: u64) -> Option<PullRequestInfo> {
    let v: Value = serde_json::from_slice(bytes)
        .ok()
        .filter(Value::is_object)?;
    // The reply must be about the pull request we asked for, on github.com.
    let named = find_addresses(&text_of(&v, "url")?)
        .into_iter()
        .find_map(|p| match p.target {
            Target::Pull(n) => Some(n),
            Target::New(_) => None,
        });
    if named != Some(number) {
        return None;
    }
    let state = match word(&v, "state").as_str() {
        "OPEN" => PullRequestInfoState::Open,
        "MERGED" => PullRequestInfoState::Merged,
        "CLOSED" => PullRequestInfoState::Closed,
        _ => return None,
    };
    let review_decision = match word(&v, "reviewDecision").as_str() {
        "APPROVED" => Some(PullRequestInfoReviewDecision::Approved),
        "CHANGES_REQUESTED" => Some(PullRequestInfoReviewDecision::ChangesRequested),
        "REVIEW_REQUIRED" => Some(PullRequestInfoReviewDecision::ReviewRequired),
        _ => None,
    };
    let mergeable = match word(&v, "mergeable").as_str() {
        "MERGEABLE" => Some(PullRequestInfoMergeable::Mergeable),
        "CONFLICTING" => Some(PullRequestInfoMergeable::Conflicting),
        "UNKNOWN" => Some(PullRequestInfoMergeable::Unknown),
        _ => None,
    };

    let rollup = || {
        v.get("statusCheckRollup")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter(|e| e.is_object())
    };
    let checks: Vec<PullRequestCheck> = rollup()
        .take(MAX_CHECKS)
        .map(|e| {
            let name = text_of(e, "name")
                .or_else(|| text_of(e, "context"))
                .unwrap_or_default();
            PullRequestCheck {
                name: neutralize_line(&name, NAME_MAX),
                status: check_status(e),
            }
        })
        .collect();
    let checks_omitted = rollup().count() - checks.len();

    // Reviews and comments together, oldest first (the sort is stable: reviews before comments at the same time), the most
    // recent kept.
    let mut all: Vec<Entry> = entries(&v, "reviews", "submittedAt", true)
        .chain(entries(&v, "comments", "createdAt", false))
        .collect();
    all.sort_by_key(|e| e.at.unwrap_or(u64::MAX));
    let comments_omitted = all.len().saturating_sub(MAX_COMMENTS);
    let comments: Vec<PullRequestComment> = all
        .into_iter()
        .skip(comments_omitted)
        .enumerate()
        .map(|(i, e)| PullRequestComment {
            id: format!("{}{}", if e.review.is_some() { 'r' } else { 'c' }, i + 1),
            kind: if e.review.is_some() {
                PullRequestCommentKind::Review
            } else {
                PullRequestCommentKind::Comment
            },
            review_state: e.review,
            author: e.author,
            at: e.at,
            body: e.body,
            truncated: e.truncated,
        })
        .collect();

    Some(PullRequestInfo {
        state,
        is_draft: v.get("isDraft").and_then(Value::as_bool).unwrap_or(false),
        title: neutralize_line(&text_of(&v, "title").unwrap_or_default(), TITLE_MAX),
        review_decision,
        mergeable,
        checks,
        checks_omitted: checks_omitted as u64,
        comments,
        comments_omitted: comments_omitted as u64,
    })
}

/// What `gh` said on its error output, as a short reason code (the engine maps it to a catalog text). Reads a bounded,
/// lower-cased copy; the text itself is never shown.
pub fn classify_failure(stderr: &str, exit_code: Option<i32>) -> &'static str {
    let s = clip_chars(stderr, 4000).to_ascii_lowercase();
    if exit_code == Some(4)
        || s.contains("gh auth login")
        || s.contains("not logged in")
        || s.contains("authentication required")
        || s.contains("bad credentials")
        || s.contains("http 401")
    {
        "pr.gh_not_logged_in"
    } else if s.contains("rate limit") || s.contains("http 429") || s.contains("secondary rate") {
        "pr.gh_rate_limited"
    } else if s.contains("could not resolve to a pullrequest")
        || s.contains("could not resolve to a repository")
        || s.contains("http 404")
        || s.contains("not found")
    {
        "pr.gh_not_found"
    } else if s.contains("error connecting")
        || s.contains("no such host")
        || s.contains("dial tcp")
        || s.contains("timeout")
        || s.contains("network is unreachable")
        || s.contains("connection refused")
        || s.contains("tls")
    {
        "pr.gh_network"
    } else {
        "pr.gh_failed"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pull(owner: &str, repo: &str, n: u64) -> Parts {
        Parts {
            owner: owner.into(),
            repo: repo.into(),
            target: Target::Pull(n),
        }
    }

    #[test]
    fn finds_what_gh_pr_create_and_git_push_print() {
        let text = "Creating pull request for feat/x into main in acme/widgets\n\nhttps://github.com/acme/widgets/pull/128\n";
        assert_eq!(find_addresses(text), vec![pull("acme", "widgets", 128)]);
        let push = "remote: Create a pull request for 'feat/cache' on GitHub by visiting:\nremote:      https://github.com/acme/tools/pull/new/feat/cache\nremote:\nTo github.com:acme/tools.git";
        assert_eq!(
            find_addresses(push),
            vec![Parts {
                owner: "acme".into(),
                repo: "tools".into(),
                target: Target::New("feat/cache".into())
            }]
        );
        // Sentence punctuation, markdown and JSON around an address.
        for around in [
            "(https://github.com/a/b/pull/7)",
            "<https://github.com/a/b/pull/7>.",
            "\"https://github.com/a/b/pull/7\",",
            "see https://github.com/a/b/pull/7, then",
            "https://github.com/a/b/pull/7/files",
            "https://github.com/a/b/pull/7?diff=split#files",
            "https://github.com/a/b/pull/7#issuecomment-1",
        ] {
            assert_eq!(find_addresses(around), vec![pull("a", "b", 7)], "{around}");
        }
    }

    #[test]
    fn refuses_other_hosts_odd_parts_and_huge_numbers() {
        for hostile in [
            "https://github.com.evil.example/a/b/pull/1",
            "https://github.com@evil.example/a/b/pull/1",
            "https://evilgithub.com/a/b/pull/1",
            "http://github.com/a/b/pull/1",
            "https://gist.github.com/a/b/pull/1",
            "https://github.com/a/b/issues/1",
            "https://github.com/a/b/pulls/1",
            "https://github.com/a/b/pull/",
            "https://github.com/a/b/pull/0",
            "https://github.com/a/b/pull/1234567890",
            "https://github.com/a/b/pull/99999999999999999999999",
            "https://github.com/a/b/pull/12abc",
            "https://github.com/a/b/pull/12%2e",
            "https://github.com/a/b/pull/-3",
            "https://github.com/../b/pull/1",
            "https://github.com/a/../pull/1",
            "https://github.com/a/./pull/1",
            "https://github.com/-a/b/pull/1",
            "https://github.com/a%2fb/c/pull/1",
            "https://github.com/a b/c/pull/1",
            "https://github.com//b/pull/1",
            "https://github.com/a/b/pull/new/../../etc",
            "https://github.com/a/b/pull/new/a//b",
            "https://github.com/a/b/pull/new/%2e%2e",
            "https://github.com/a/b/pull/new/",
            "https://github.com/a/b/pull/new/x.lock",
        ] {
            assert_eq!(find_addresses(hostile), vec![], "{hostile}");
        }
        let long_owner = format!("https://github.com/{}/b/pull/1", "a".repeat(40));
        assert!(find_addresses(&long_owner).is_empty());
        let long_repo = format!("https://github.com/a/{}/pull/1", "b".repeat(101));
        assert!(find_addresses(&long_repo).is_empty());
        let long_branch = format!("https://github.com/a/b/pull/new/{}", "x".repeat(201));
        assert!(find_addresses(&long_branch).is_empty());
        // A good address after a hostile one is still found.
        assert_eq!(
            find_addresses("https://github.com.evil/a/b/pull/1 https://github.com/a/b/pull/2"),
            vec![pull("a", "b", 2)]
        );
    }

    #[test]
    fn the_address_is_rebuilt_from_parts_and_never_from_text() {
        assert_eq!(
            pull("acme", "widgets", 5).url().as_deref(),
            Some("https://github.com/acme/widgets/pull/5")
        );
        assert_eq!(
            Parts {
                owner: "acme".into(),
                repo: "tools".into(),
                target: Target::New("feat/a-b_c.d".into())
            }
            .url()
            .as_deref(),
            Some("https://github.com/acme/tools/pull/new/feat/a-b_c.d")
        );
        for bad in [
            pull("a/b", "c", 1),
            pull("a", "b/../c", 1),
            pull("a", "..", 1),
            pull("a b", "c", 1),
            pull("a", "c?x=1", 1),
            pull("a", "c#x", 1),
            pull("a", "c", 0),
            pull("a", "c", MAX_NUMBER + 1),
            pull("", "c", 1),
            pull("a", "", 1),
            Parts {
                owner: "a".into(),
                repo: "b".into(),
                target: Target::New("../x".into()),
            },
            Parts {
                owner: "a".into(),
                repo: "b".into(),
                target: Target::New("x?y".into()),
            },
        ] {
            assert_eq!(bad.url(), None, "{bad:?}");
        }
    }

    #[test]
    fn only_commands_that_talk_to_github_count() {
        for yes in [
            "gh pr create --fill",
            "cd app && git push -u origin feat/x",
            "git -C /tmp/x push",
            "/opt/homebrew/bin/gh pr view 3",
            "FOO=1 gh pr create",
            "bash -c \"gh pr create\"",
        ] {
            assert!(is_github_command(yes), "{yes}");
        }
        for no in [
            "cat CHANGELOG.md",
            "git log --oneline",
            "git commit -m push",
            "echo ghost",
            "npm test",
        ] {
            assert!(!is_github_command(no), "{no}");
        }
    }

    fn message(command: &str, output: &str, at: u64) -> Message {
        let code = |text: &str| {
            ContentBlock::CodeBlock(CodeBlock {
                kind: Default::default(),
                language: None,
                text: text.into(),
                path: None,
                truncated: false,
                full_media: None,
            })
        };
        Message {
            id: format!("msg_{at}"),
            session_id: "ses_1".into(),
            rev: at,
            ordinal: at,
            role: MessageRole::Assistant,
            origin: MessageOrigin::Model,
            author: MessageAuthor {
                kind: MessageAuthorKind::Agent,
                principal_id: None,
                label: None,
            },
            subagent_id: None,
            created_at: at,
            completed_at: Some(at),
            status: MessageStatus::Complete,
            delivery: None,
            model: None,
            usage: None,
            redactions: 0,
            blocks: vec![Block::ToolBlock(ToolBlock {
                kind: Default::default(),
                tool_use_id: Some("t".into()),
                tool_id: None,
                label: crate::label::LocalText::tool("Bash"),
                icon: crate::tools::classify_tool("Bash").icon,
                mcp_server: None,
                name: "Bash".into(),
                status: ToolBlockStatus::Done,
                started_at: Some(at),
                ended_at: Some(at),
                duration_ms: Some(1),
                output_timing: ToolBlockOutputTiming::FinalOnly,
                input: ToolBlockInput {
                    summary: None,
                    blocks: vec![code(command)],
                },
                result: Some(ToolBlockResult {
                    is_error: false,
                    summary: None,
                    exit_code: Some(0),
                    interrupted: false,
                    blocks: vec![code(output)],
                    truncated: false,
                    full_media: None,
                }),
            })],
        }
    }

    #[test]
    fn the_list_is_most_recent_first_deduplicated_and_hides_create_links_of_repos_that_have_a_pull()
    {
        let mut b = LinkBuilder::new();
        for m in [
            message(
                "git push",
                "remote: https://github.com/acme/tools/pull/new/feat/a",
                1,
            ),
            message(
                "git push",
                "remote: https://github.com/acme/widgets/pull/new/feat/b",
                2,
            ),
            message("gh pr create", "https://github.com/acme/widgets/pull/10", 3),
            message("gh pr view 4", "https://github.com/acme/other/pull/4", 4),
            message(
                "gh pr view 10",
                "https://github.com/ACME/widgets/pull/10",
                5,
            ),
            // A file that merely quotes a pull request does not count.
            message("cat NOTES.md", "see https://github.com/x/y/pull/99", 6),
        ] {
            b.push(&m);
        }
        let links = b.finish();
        let shown: Vec<(PullRequestLinkKind, String, Option<u64>, u64)> = links
            .iter()
            .map(|l| {
                (
                    l.kind,
                    format!("{}/{}", l.owner, l.repo),
                    l.number,
                    l.last_at,
                )
            })
            .collect();
        assert_eq!(
            shown,
            vec![
                (
                    PullRequestLinkKind::Pull,
                    "ACME/widgets".to_string(),
                    Some(10),
                    5
                ),
                (
                    PullRequestLinkKind::Pull,
                    "acme/other".to_string(),
                    Some(4),
                    4
                ),
                (PullRequestLinkKind::New, "acme/tools".to_string(), None, 1),
            ]
        );
        assert!(is_listed(&links, &pull("acme", "widgets", 10)));
        assert!(!is_listed(&links, &pull("acme", "widgets", 11)));
        assert!(!is_listed(&links, &pull("x", "y", 99)));
    }

    #[test]
    fn the_list_is_bounded() {
        let mut b = LinkBuilder::new();
        for n in 1..=500u64 {
            b.push(&message(
                "gh pr view",
                &format!("https://github.com/a/b/pull/{n}"),
                n,
            ));
        }
        let links = b.finish();
        assert_eq!(links.len(), MAX_LINKS);
        assert_eq!(links[0].number, Some(500));
    }

    fn view(extra: &str) -> Vec<u8> {
        format!(
            r#"{{"url":"https://github.com/acme/widgets/pull/128","state":"OPEN","isDraft":false,"title":"Add a cache","reviewDecision":"CHANGES_REQUESTED","mergeable":"MERGEABLE",{extra}}}"#
        )
        .into_bytes()
    }

    #[test]
    fn reads_state_checks_reviews_and_comments() {
        let json = view(
            r#""statusCheckRollup":[
                {"__typename":"CheckRun","name":"build","status":"COMPLETED","conclusion":"SUCCESS"},
                {"__typename":"CheckRun","name":"unit","status":"COMPLETED","conclusion":"FAILURE"},
                {"__typename":"CheckRun","name":"lint","status":"IN_PROGRESS","conclusion":""},
                {"__typename":"CheckRun","name":"docs","status":"COMPLETED","conclusion":"SKIPPED"},
                {"__typename":"StatusContext","context":"ci/legacy","state":"PENDING"}],
              "reviews":[
                {"author":{"login":"jdoe"},"state":"CHANGES_REQUESTED","body":"The key needs the user id.","submittedAt":"2026-11-08T10:00:00Z"},
                {"author":{"login":"quiet"},"state":"COMMENTED","body":"","submittedAt":"2026-11-08T09:00:00Z"},
                {"author":{"login":"ok"},"state":"APPROVED","body":"","submittedAt":"2026-11-08T11:00:00Z"}],
              "comments":[{"author":{"login":"octocat"},"body":"Please add a test.","createdAt":"2026-11-08T10:30:00Z"}]"#,
        );
        let info = parse_view(&json, 128).unwrap();
        assert_eq!(info.state, PullRequestInfoState::Open);
        assert_eq!(
            info.review_decision,
            Some(PullRequestInfoReviewDecision::ChangesRequested)
        );
        assert_eq!(info.mergeable, Some(PullRequestInfoMergeable::Mergeable));
        let statuses: Vec<_> = info
            .checks
            .iter()
            .map(|c| (c.name.as_str(), c.status))
            .collect();
        assert_eq!(
            statuses,
            vec![
                ("build", PullRequestCheckStatus::Passed),
                ("unit", PullRequestCheckStatus::Failed),
                ("lint", PullRequestCheckStatus::Pending),
                ("docs", PullRequestCheckStatus::Skipped),
                ("ci/legacy", PullRequestCheckStatus::Pending),
            ]
        );
        // Oldest first; an empty plain review is dropped, an approval without text is kept.
        let who: Vec<_> = info
            .comments
            .iter()
            .map(|c| (c.id.as_str(), c.author.as_str(), c.review_state))
            .collect();
        assert_eq!(
            who,
            vec![
                (
                    "r1",
                    "jdoe",
                    Some(PullRequestCommentReviewState::ChangesRequested)
                ),
                ("c2", "octocat", None),
                ("r3", "ok", Some(PullRequestCommentReviewState::Approved)),
            ]
        );
        assert_eq!(info.comments[0].body, "The key needs the user id.");
        assert!(info.comments[0].at.is_some());
    }

    #[test]
    fn minimised_comments_are_not_shown() {
        let json = view(
            r#""comments":[{"author":{"login":"spam"},"body":"buy now","createdAt":"2026-11-08T10:00:00Z","isMinimized":true,"minimizedReason":"SPAM"},{"author":{"login":"ok"},"body":"fine","createdAt":"2026-11-08T11:00:00Z","isMinimized":false}],"reviews":[{"author":{"login":"x"},"state":"APPROVED","body":"hidden","submittedAt":"2026-11-08T09:00:00Z","isMinimized":true}]"#,
        );
        let info = parse_view(&json, 128).unwrap();
        assert_eq!(info.comments.len(), 1);
        assert_eq!(info.comments[0].body, "fine");
    }

    #[test]
    fn a_merged_draft_and_missing_fields_are_read_without_failing() {
        let json = br#"{"url":"https://github.com/a/b/pull/3","state":"MERGED","isDraft":true,"title":"x"}"#;
        let info = parse_view(json, 3).unwrap();
        assert_eq!(info.state, PullRequestInfoState::Merged);
        assert!(info.is_draft && info.checks.is_empty() && info.comments.is_empty());
        assert_eq!(info.review_decision, None);
        assert_eq!(info.mergeable, None);
    }

    #[test]
    fn hostile_answers_are_refused_or_neutralised_and_bounded() {
        // Not the pull request asked for, another host, no URL, not an object, not JSON.
        assert!(parse_view(&view(r#""x":1"#), 129).is_none());
        assert!(parse_view(
            br#"{"url":"https://evil.example/a/b/pull/3","state":"OPEN"}"#,
            3
        )
        .is_none());
        assert!(parse_view(
            br#"{"url":"https://github.com.evil/a/b/pull/3","state":"OPEN"}"#,
            3
        )
        .is_none());
        assert!(parse_view(br#"{"state":"OPEN"}"#, 3).is_none());
        assert!(parse_view(
            br#"{"url":"https://github.com/a/b/pull/3","state":"WEIRD"}"#,
            3
        )
        .is_none());
        assert!(parse_view(b"[1,2]", 3).is_none());
        assert!(parse_view(b"not json", 3).is_none());
        assert!(parse_view(b"", 3).is_none());
        // Escape sequences, bidi controls, secrets, huge fields, wrong types.
        let big = "x".repeat(50_000);
        let token = "ghp_abcdefghijklmnopqrstuvwxyz0123456789ABCD";
        let json = format!(
            r#"{{"url":"https://github.com/a/b/pull/3","state":"OPEN","title":"T\u001b[31mitle\u202e {big}",
               "statusCheckRollup":[{{"name":"n\u001b]0;pwn\u0007ame{big}","conclusion":"SUCCESS"}}, 5, null, "x"],
               "reviews":[{{"author":{{"login":"ev\u001b[1mil"}},"state":"APPROVED","body":"{token} {big}"}}, 7],
               "comments":[{{"author":null,"body":"<img src=x onerror=alert(1)> [click](javascript:alert(1))"}},{{"body":5}}]}}"#
        );
        let info = parse_view(json.as_bytes(), 3).unwrap();
        assert!(
            info.title.chars().count() <= 300
                && !info.title.contains('\u{1b}')
                && !info.title.contains('\u{202e}')
        );
        assert_eq!(info.checks.len(), 1);
        assert!(
            info.checks[0].name.chars().count() <= 200
                && !info.checks[0].name.contains('\u{1b}')
                && !info.checks[0].name.contains("pwn")
        );
        let review = &info.comments[0];
        assert_eq!(review.author, "evil");
        assert!(review.body.chars().count() <= BODY_MAX && review.truncated);
        assert!(!review.body.contains(token), "secret masked");
        // Markup stays text: it is the frame's job to show it as text; the engine only bounds it.
        assert_eq!(info.comments[1].author, "");
        assert!(info.comments[1].body.contains("javascript:alert(1)"));
    }

    #[test]
    fn counts_are_capped_and_the_most_recent_comments_are_kept() {
        let checks: Vec<String> = (0..300)
            .map(|i| format!(r#"{{"name":"c{i}","conclusion":"SUCCESS"}}"#))
            .collect();
        let comments: Vec<String> = (0..200)
            .map(|i| {
                format!(
                    r#"{{"author":{{"login":"u{i}"}},"body":"n{i}","createdAt":"2026-11-08T10:{:02}:{:02}Z"}}"#,
                    i / 60,
                    i % 60
                )
            })
            .collect();
        let json = view(&format!(
            r#""statusCheckRollup":[{}],"comments":[{}]"#,
            checks.join(","),
            comments.join(",")
        ));
        let info = parse_view(&json, 128).unwrap();
        assert_eq!(info.checks.len(), MAX_CHECKS);
        assert_eq!(info.checks_omitted, 200);
        assert_eq!(info.comments.len(), MAX_COMMENTS);
        assert_eq!(info.comments_omitted, 150);
        assert_eq!(info.comments.last().unwrap().body, "n199");
        assert_eq!(info.comments[0].body, "n150");
    }

    #[test]
    fn a_failure_is_told_in_plain_words_not_with_githubs_text() {
        assert_eq!(classify_failure("", Some(4)), "pr.gh_not_logged_in");
        assert_eq!(
            classify_failure(
                "To get started with GitHub CLI, please run:  gh auth login",
                Some(1)
            ),
            "pr.gh_not_logged_in"
        );
        assert_eq!(
            classify_failure(
                "GraphQL: API rate limit already exceeded for user ID 1.",
                Some(1)
            ),
            "pr.gh_rate_limited"
        );
        assert_eq!(
            classify_failure("GraphQL: Could not resolve to a PullRequest with the number of 9. (repository.pullRequest)", Some(1)),
            "pr.gh_not_found"
        );
        assert_eq!(
            classify_failure(
                "error connecting to api.github.com\ncheck your internet connection",
                Some(1)
            ),
            "pr.gh_network"
        );
        assert_eq!(classify_failure("something else", Some(1)), "pr.gh_failed");
    }
}
