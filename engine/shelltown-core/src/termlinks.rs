//! A path the CLI printed in a terminal, clicked with ⌘ (issue #127). What a terminal shows is untrusted: the text is
//! only a candidate, and nothing here trusts it. The engine parses it, resolves it itself from the folder the terminal
//! started in, and decides whether it may be opened, shown, or must be confirmed on the notch first.
use crate::deliverables::{check_default_open, OPEN_MAX_BYTES};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Component, Path, PathBuf};

/// Longest candidate the engine looks at, in bytes.
pub const MAX_TEXT: usize = 512;

/// Extensions that run code, install software, load a web page or point at an address: never opened from a terminal link.
const DENIED_EXTENSIONS: [&str; 47] = [
    "app",
    "command",
    "tool",
    "sh",
    "bash",
    "zsh",
    "fish",
    "csh",
    "ksh",
    "py",
    "rb",
    "pl",
    "php",
    "js",
    "mjs",
    "cjs",
    "jar",
    "scpt",
    "scptd",
    "applescript",
    "workflow",
    "action",
    "pkg",
    "mpkg",
    "dmg",
    "exe",
    "bat",
    "cmd",
    "com",
    "msi",
    "terminal",
    "webloc",
    "url",
    "inetloc",
    "fileloc",
    "afploc",
    "ftploc",
    "mobileconfig",
    "shortcut",
    "code-workspace",
    "html",
    "htm",
    "xhtml",
    "svg",
    "webarchive",
    "prefpane",
    "saver",
];

/// Why a link is not followed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkRefusal {
    /// Not something that can be a path.
    Text,
    /// Nothing there, not a regular file or a folder, or too big.
    Missing,
    /// A link, a way out of the project, an executable, a script, an installer, a web page, or a file that chooses its application.
    Unsafe,
}

/// What a candidate resolved to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkTarget {
    /// The real path (links resolved).
    pub path: PathBuf,
    /// A folder: shown in Finder, never opened.
    pub is_dir: bool,
    /// Inside the project folder. Otherwise the person confirms on the notch first.
    pub inside: bool,
}

/// The path part of `text`: surrounding quotes and trailing punctuation removed, then a `:line` or `:line:column` suffix.
/// `None` for anything that is not plain path text (a control character, an address, a user name after `~`, a colon left).
pub fn candidate(text: &str) -> Option<String> {
    let mut s = text.trim();
    if s.is_empty() || s.len() > MAX_TEXT || s.chars().any(char::is_control) {
        return None;
    }
    loop {
        let t = s.trim_end_matches([
            '.', ',', ';', ':', '!', '?', ')', ']', '}', '>', '\'', '"', '`',
        ]);
        let t = t.trim_start_matches(['(', '[', '{', '<', '\'', '"', '`']);
        if t == s {
            break;
        }
        s = t;
    }
    for _ in 0..2 {
        match s.rsplit_once(':') {
            Some((head, tail)) if !tail.is_empty() && tail.bytes().all(|b| b.is_ascii_digit()) => {
                s = head;
            }
            _ => break,
        }
    }
    if s.is_empty()
        || s.contains(':')
        || s.contains("//")
        || (s.starts_with('~') && !s.starts_with("~/"))
    {
        return None;
    }
    Some(s.to_string())
}

/// `.` and `..` resolved on the text alone, without touching the disk.
fn lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in path.components() {
        match c {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// Resolves `text` from `base` (the folder the terminal started in). `root` is the project folder, if there is one: a
/// path inside it is opened at once, a path elsewhere is returned for confirmation. `home` expands `~/`.
pub fn resolve(
    base: &Path,
    root: Option<&Path>,
    home: Option<&Path>,
    text: &str,
) -> Result<LinkTarget, LinkRefusal> {
    let cand = candidate(text).ok_or(LinkRefusal::Text)?;
    let wanted = if let Some(rest) = cand.strip_prefix("~/") {
        home.ok_or(LinkRefusal::Text)?.join(rest)
    } else {
        base.join(&cand)
    };
    resolve_path(root, &wanted)
}

/// The checks on a path already chosen (also run again when a confirmation on the notch comes back, on the real path it showed).
pub fn resolve_path(root: Option<&Path>, wanted: &Path) -> Result<LinkTarget, LinkRefusal> {
    let full = lexical(wanted);
    if !full.is_absolute() {
        return Err(LinkRefusal::Text);
    }
    let missing = |_| LinkRefusal::Missing;
    let sym = std::fs::symlink_metadata(&full).map_err(missing)?;
    if sym.file_type().is_symlink() {
        return Err(LinkRefusal::Unsafe);
    }
    let real = std::fs::canonicalize(&full).map_err(missing)?;
    let real_root = root.and_then(|r| std::fs::canonicalize(r).ok());
    let inside = match (root, &real_root) {
        (Some(r), Some(rr)) => {
            let lexically_in = full.starts_with(r) || full.starts_with(rr);
            let really_in = real.starts_with(rr);
            if lexically_in && !really_in {
                return Err(LinkRefusal::Unsafe); // a folder of the project that leads out
            }
            really_in
        }
        _ => false,
    };
    if let (true, Some(rr)) = (inside, &real_root) {
        let hidden = real
            .strip_prefix(rr)
            .map_err(|_| LinkRefusal::Unsafe)?
            .components()
            .any(|c| c.as_os_str().to_str().is_none_or(|n| n.starts_with('.')));
        if hidden {
            return Err(LinkRefusal::Unsafe);
        }
    }
    let meta = std::fs::metadata(&real).map_err(missing)?;
    if meta.is_dir() {
        return Ok(LinkTarget {
            path: real,
            is_dir: true,
            inside,
        });
    }
    if !meta.is_file() || meta.size() > OPEN_MAX_BYTES {
        return Err(LinkRefusal::Missing);
    }
    if meta.nlink() > 1 || meta.permissions().mode() & 0o111 != 0 {
        return Err(LinkRefusal::Unsafe);
    }
    let ext = real
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase);
    if ext
        .as_deref()
        .is_some_and(|e| DENIED_EXTENSIONS.contains(&e))
    {
        return Err(LinkRefusal::Unsafe);
    }
    check_default_open(&real).map_err(|_| LinkRefusal::Unsafe)?;
    Ok(LinkTarget {
        path: real,
        is_dir: false,
        inside,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    fn dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("mt-tl-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::canonicalize(&d).unwrap()
    }

    fn file(p: &Path, mode: u32) {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, b"x").unwrap();
        std::fs::set_permissions(p, std::fs::Permissions::from_mode(mode)).unwrap();
    }

    #[test]
    fn candidates_lose_line_numbers_and_punctuation() {
        assert_eq!(
            candidate("src/main.rs:42:7").as_deref(),
            Some("src/main.rs")
        );
        assert_eq!(candidate("(src/main.rs).").as_deref(), Some("src/main.rs"));
        assert_eq!(candidate("\"a b/c.txt\",").as_deref(), Some("a b/c.txt"));
        assert_eq!(candidate("~/notes.md").as_deref(), Some("~/notes.md"));
    }

    #[test]
    fn candidates_refuse_what_is_not_a_path() {
        for t in [
            "",
            "  ",
            "https://x.test/a",
            "file:///etc/passwd",
            "~root/x",
            "a\u{1b}b",
            "a\nb",
            "javascript:alert(1)",
            "//host/x",
        ] {
            assert_eq!(candidate(t), None, "{t:?}");
        }
        assert_eq!(candidate(&"a".repeat(MAX_TEXT + 1)), None);
    }

    #[test]
    fn inside_files_and_folders() {
        let root = dir("in");
        file(&root.join("src/a.txt"), 0o644);
        let t = resolve(&root, Some(&root), None, "src/a.txt:3").unwrap();
        assert!(t.inside && !t.is_dir);
        let t = resolve(&root.join("src"), Some(&root), None, "../src").unwrap();
        assert!(t.inside && t.is_dir);
        assert_eq!(
            resolve(&root, Some(&root), None, "src/none.txt"),
            Err(LinkRefusal::Missing)
        );
    }

    #[test]
    fn outside_is_flagged_not_refused() {
        let root = dir("proj");
        let other = dir("other");
        file(&other.join("n.txt"), 0o644);
        let t = resolve(
            &root,
            Some(&root),
            None,
            other.join("n.txt").to_str().unwrap(),
        )
        .unwrap();
        assert!(!t.inside);
        let t = resolve(&root, None, Some(&other), "~/n.txt").unwrap();
        assert!(!t.inside);
    }

    #[test]
    fn unsafe_things_are_refused() {
        let root = dir("bad");
        let out = dir("bad-out");
        file(&out.join("secret.txt"), 0o644);
        file(&root.join("run.bin"), 0o755);
        file(&root.join("go.sh"), 0o644);
        file(&root.join("page.HTML"), 0o644);
        file(&root.join(".hidden/x.txt"), 0o644);
        file(&root.join(".env"), 0o644);
        std::fs::hard_link(root.join("go.sh"), root.join("twin.txt")).unwrap();
        symlink(out.join("secret.txt"), root.join("link.txt")).unwrap();
        symlink(&out, root.join("outdir")).unwrap();
        for t in [
            "run.bin",
            "go.sh",
            "page.HTML",
            ".hidden/x.txt",
            ".env",
            "twin.txt",
            "link.txt",
            "outdir/secret.txt",
        ] {
            assert_eq!(
                resolve(&root, Some(&root), None, t),
                Err(LinkRefusal::Unsafe),
                "{t}"
            );
        }
    }

    #[test]
    fn dotdot_cannot_hide_a_way_out() {
        let root = dir("dd");
        let out = dir("dd-out");
        file(&out.join("f.txt"), 0o644);
        symlink(&out, root.join("w")).unwrap();
        // A symlinked folder of the project that leads out is refused, whatever the spelling.
        assert_eq!(
            resolve(&root, Some(&root), None, "w/f.txt"),
            Err(LinkRefusal::Unsafe)
        );
        assert_eq!(
            resolve(&root, Some(&root), None, "./w/./f.txt"),
            Err(LinkRefusal::Unsafe)
        );
    }
}
