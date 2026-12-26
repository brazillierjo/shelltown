//! Deliverables of a session: the files it produced that a person reads or opens (documents, web pages, images) and the
//! Claude artifacts it published (`artifacts`), with their successive versions, built from the messages the engine already holds.
//!
//! Pure and bounded, like `review`. The input is the tool calls of the transcript (hostile text, already neutralised and
//! masked); nothing here reads the transcript file or runs a command. The one function that touches the disk,
//! `resolve_confined`, only resolves a path the engine already holds and refuses anything that leaves the project folder.
use crate::artifacts::{self, Call, Link};
use crate::fingerprint::sha256_hex;
use crate::protocol::*;
use crate::review::{is_edit_tool, safe_path, was_created};
use std::collections::{HashMap, VecDeque};
use std::path::{Component, Path, PathBuf};

/// Deliverables kept in an answer; the others are counted.
pub const MAX_DELIVERABLES: usize = 100;
/// Versions kept per deliverable (the most recent).
pub const MAX_VERSIONS: usize = 20;
/// Text of all the versions of an answer (the same budget as the review). The latest versions are kept first.
pub use crate::review::TEXT_BUDGET;
/// A file bigger than this is not opened by Shelltown.
pub const OPEN_MAX_BYTES: u64 = 512 * 1024 * 1024;
/// An image bigger than this is not shown in the conversation (a preview, not a transfer).
pub const IMAGE_MAX_BYTES: u64 = 16 * 1024 * 1024;

/// Where the file is in the listing: a document, a web page or an image, and how the page may show it. Decided by the
/// extension only (the content is hostile and never inspected): the same file name always classifies the same way.
pub fn classify(extension: &str) -> Option<(DeliverableKind, DeliverablePreview)> {
    use DeliverableKind::*;
    use DeliverablePreview as P;
    Some(match extension {
        "md" | "markdown" => (Document, P::Markdown),
        "txt" => (Document, P::Text),
        "csv" => (Document, P::Table),
        "json" => (Document, P::Source),
        "pdf" | "docx" | "xlsx" | "pptx" => (Document, P::None),
        "html" | "htm" => (Web, P::Source),
        e if image_mime(e).is_some() => (Image, P::None),
        "svg" => (Image, P::Source),
        _ => return None,
    })
}

/// Folders that hold tools' output or dependencies, not something a session delivers.
const PLUMBING_DIRS: [&str; 7] = [
    "node_modules",
    "target",
    "dist",
    "build",
    "vendor",
    "__pycache__",
    "coverage",
];

/// Manifests and configuration that happen to be in a deliverable format.
fn is_plumbing_file(name: &str) -> bool {
    matches!(
        name,
        "package.json" | "package-lock.json" | "composer.json" | "deno.json" | "jsconfig.json"
    ) || (name.starts_with("tsconfig") && name.ends_with(".json"))
        || name.ends_with(".config.json")
}

/// The extension (lowercase) of a deliverable and its classification, or `None` for an ordinary source file or a path that
/// does not look like something to deliver (hidden folder, dependencies, build output, manifest).
pub fn classify_path(display: &str) -> Option<(String, DeliverableKind, DeliverablePreview)> {
    let mut parts = display.trim_start_matches("…/").split('/').peekable();
    let mut name = "";
    while let Some(part) = parts.next() {
        if parts.peek().is_some() {
            if part.starts_with('.') || PLUMBING_DIRS.contains(&part) {
                return None;
            }
        } else {
            name = part;
        }
    }
    if name.starts_with('.') || is_plumbing_file(name) {
        return None;
    }
    let ext = name.rsplit_once('.')?.1.to_ascii_lowercase();
    let (kind, preview) = classify(&ext)?;
    Some((ext, kind, preview))
}

/// Stable identifier: a digest of the session and the relative path, never a readable path.
pub fn deliverable_id(session_id: &str, path: &PathRef) -> String {
    let hex =
        sha256_hex(format!("dlv\n{session_id}\n{:?}\n{}", path.scope, path.display).as_bytes());
    format!("dlv_{}", &hex[..16])
}

/// Stable identifier of an artifact: a digest of the session and the link.
fn artifact_id(session_id: &str, link: &Link) -> String {
    let hex = sha256_hex(format!("dlv-artifact\n{session_id}\n{}", link.url()).as_bytes());
    format!("dlv_{}", &hex[..16])
}

struct VersionAcc {
    message_id: String,
    at: u64,
    how: DeliverableVersionHow,
    /// The whole text, or the part the transcript kept; `None` for an edit and for a binary format.
    text: Option<(String, bool)>,
}

/// What a deliverable is.
enum What {
    File(PathRef),
    /// An artifact: its link and the title of its latest publication that had one.
    Artifact(Link, Option<String>),
}

struct Acc {
    what: What,
    ext: String,
    kind: DeliverableKind,
    preview: DeliverablePreview,
    versions: VecDeque<VersionAcc>,
    dropped: u64,
    last_at: u64,
}

/// What `session.deliverables` returns, before the protocol wrapping.
pub struct Deliverables {
    pub items: Vec<Deliverable>,
    pub omitted: u64,
}

/// Feed it the messages of a session in order, then `finish`.
pub struct DeliverablesBuilder {
    session_id: String,
    files: Vec<Acc>,
    index: HashMap<String, usize>,
    /// `false` for a listing (a project's): the texts are neither copied nor returned, their `content` still says what the
    /// transcript holds.
    with_text: bool,
}

impl DeliverablesBuilder {
    pub fn new(session_id: &str) -> Self {
        Self {
            session_id: session_id.to_string(),
            files: Vec::new(),
            index: HashMap::new(),
            with_text: true,
        }
    }

    /// A builder for a listing: no text.
    pub fn listing(session_id: &str) -> Self {
        Self {
            with_text: false,
            ..Self::new(session_id)
        }
    }

    /// One message, in the order of the session. Only successful edit tool calls, and artifact publications, count.
    pub fn push(&mut self, m: &Message) {
        for block in &m.blocks {
            let Block::ToolBlock(t) = block else { continue };
            if t.name == artifacts::TOOL {
                let at = t.ended_at.or(t.started_at).unwrap_or(m.created_at);
                match artifacts::read_call(t) {
                    Some(Call::Published {
                        link,
                        title,
                        update,
                    }) => self.publish(&m.id, link, title, update, at),
                    Some(Call::Deleted(link)) => self.forget(&Self::artifact_key(&link)),
                    None => {}
                }
                continue;
            }
            if !is_edit_tool(&t.name) || t.status != ToolBlockStatus::Done {
                continue;
            }
            let at = t.ended_at.or(t.started_at).unwrap_or(m.created_at);
            let created = was_created(t);
            for c in &t.input.blocks {
                match c {
                    ContentBlock::CodeBlock(code) if t.name == "Write" => {
                        if let Some(path) = &code.path {
                            self.write(&m.id, path, (&code.text, code.truncated), created, at);
                        }
                    }
                    ContentBlock::DiffBlock(d) => self.diff(&m.id, d, at),
                    _ => {}
                }
            }
        }
    }

    fn key(path: &PathRef) -> String {
        format!("{:?}|{}", path.scope, path.display)
    }

    fn artifact_key(link: &Link) -> String {
        format!("artifact|{}", link.url())
    }

    /// A deliverable that is no longer one (a deleted file or artifact). Indexes after it stay valid because the slot is
    /// emptied, not removed.
    fn forget(&mut self, key: &str) {
        if let Some(i) = self.index.remove(key) {
            self.files[i].versions.clear();
        }
    }

    /// An artifact published: one deliverable per link, a version per publication, the latest title given.
    fn publish(
        &mut self,
        message_id: &str,
        link: Link,
        title: Option<String>,
        update: bool,
        at: u64,
    ) {
        let key = Self::artifact_key(&link);
        let i = match self.index.get(&key) {
            Some(i) => *i,
            None => {
                self.files.push(Acc {
                    what: What::Artifact(link, None),
                    ext: String::new(),
                    kind: DeliverableKind::Artifact,
                    preview: DeliverablePreview::None,
                    versions: VecDeque::new(),
                    dropped: 0,
                    last_at: at,
                });
                self.index.insert(key, self.files.len() - 1);
                self.files.len() - 1
            }
        };
        let f = &mut self.files[i];
        if let (What::Artifact(_, kept), Some(t)) = (&mut f.what, title) {
            *kept = Some(t);
        }
        // A page this session had not published before is a new version of one published elsewhere when the call named it.
        let how = if f.versions.is_empty() && f.dropped == 0 && !update {
            DeliverableVersionHow::Create
        } else {
            DeliverableVersionHow::Rewrite
        };
        Self::add(f, message_id, how, None, at);
    }

    fn write(
        &mut self,
        message_id: &str,
        path: &PathRef,
        (text, cut): (&str, bool),
        created: bool,
        at: u64,
    ) {
        let path = safe_path(path);
        let Some((ext, kind, preview)) = classify_path(&path.display) else {
            return;
        };
        let key = Self::key(&path);
        let i = match self.index.get(&key) {
            Some(i) => *i,
            None => {
                self.files.push(Acc {
                    what: What::File(path),
                    ext,
                    kind,
                    preview,
                    versions: VecDeque::new(),
                    dropped: 0,
                    last_at: at,
                });
                self.index.insert(key, self.files.len() - 1);
                self.files.len() - 1
            }
        };
        let with_text = self.with_text;
        let f = &mut self.files[i];
        // A binary format is not text: what a tool call carries for it is not shown. A listing keeps no text.
        let text = (f.preview != DeliverablePreview::None).then(|| {
            let kept = if with_text {
                text.to_string()
            } else {
                String::new()
            };
            (kept, cut)
        });
        // Whether a file existed before is only known from the tool's answer ("File created").
        let how = if created && f.versions.is_empty() && f.dropped == 0 {
            DeliverableVersionHow::Create
        } else {
            DeliverableVersionHow::Rewrite
        };
        Self::add(f, message_id, how, text, at);
    }

    fn add(
        f: &mut Acc,
        message_id: &str,
        how: DeliverableVersionHow,
        text: Option<(String, bool)>,
        at: u64,
    ) {
        f.last_at = f.last_at.max(at);
        if f.versions.len() == MAX_VERSIONS {
            f.versions.pop_front();
            f.dropped += 1;
        }
        f.versions.push_back(VersionAcc {
            message_id: message_id.to_string(),
            at,
            how,
            text,
        });
    }

    fn diff(&mut self, message_id: &str, d: &DiffBlock, at: u64) {
        let Some(path) = &d.path else { return };
        match d.change {
            // Codex `add`: the whole text of the file as added lines.
            DiffBlockChange::Create => {
                let text: Vec<&str> = d
                    .hunks
                    .iter()
                    .flat_map(|h| &h.lines)
                    .filter_map(|l| l.strip_prefix('+'))
                    .collect();
                let text = text.join("\n");
                self.write(message_id, path, (&text, d.truncated), true, at);
            }
            DiffBlockChange::Delete => self.forget(&Self::key(&safe_path(path))),
            DiffBlockChange::Modify | DiffBlockChange::Rename => {
                // An edit of a file this session produced is a new version whose content the transcript does not have.
                let key = Self::key(&safe_path(path));
                if let Some(i) = self.index.get(&key).copied() {
                    Self::add(
                        &mut self.files[i],
                        message_id,
                        DeliverableVersionHow::Edit,
                        None,
                        at,
                    );
                }
            }
        }
    }

    /// The listing, most recently written first. `openable`: the project folder exists on this Mac (the engine knows); the
    /// path must also be inside it. `links`: the session is a real one, whose artifacts can be opened in the browser (a demo's
    /// are fictional).
    pub fn finish(self, openable: bool, links: bool) -> Deliverables {
        let (session_id, with_text) = (self.session_id, self.with_text);
        let mut files: Vec<Acc> = self
            .files
            .into_iter()
            .filter(|f| !f.versions.is_empty())
            .collect();
        // Stable: files written at the same time keep the order they were first seen in.
        files.sort_by_key(|f| std::cmp::Reverse(f.last_at));
        let total = files.len();
        // The budget goes to the latest versions first, whichever file they belong to.
        let mut order: Vec<(usize, usize)> = files
            .iter()
            .enumerate()
            .flat_map(|(fi, f)| (0..f.versions.len()).map(move |vi| (fi, vi)))
            .filter(|(fi, _)| *fi < MAX_DELIVERABLES)
            .collect();
        order.sort_by_key(|(fi, vi)| std::cmp::Reverse((files[*fi].versions[*vi].at, *fi, *vi)));
        let mut spent = 0usize;
        let mut over: std::collections::HashSet<(usize, usize)> = std::collections::HashSet::new();
        for (fi, vi) in order {
            let Some((text, _)) = &files[fi].versions[vi].text else {
                continue;
            };
            if spent + text.len() > TEXT_BUDGET {
                over.insert((fi, vi));
            } else {
                spent += text.len();
            }
        }
        let items = files
            .into_iter()
            .enumerate()
            .take(MAX_DELIVERABLES)
            .map(|(fi, f)| {
                let first_rank = f.dropped;
                let versions: Vec<DeliverableVersion> = f
                    .versions
                    .into_iter()
                    .enumerate()
                    .map(|(vi, v)| {
                        let (content, text) = match v.text {
                            Some(_) if over.contains(&(fi, vi)) => {
                                (DeliverableVersionContent::Budget, None)
                            }
                            Some((t, cut)) => (
                                if cut {
                                    DeliverableVersionContent::Cut
                                } else {
                                    DeliverableVersionContent::Full
                                },
                                with_text.then_some(t),
                            ),
                            None => (DeliverableVersionContent::Unknown, None),
                        };
                        DeliverableVersion {
                            n: vi as u64 + 1,
                            message_id: v.message_id,
                            at: v.at,
                            how: v.how,
                            content,
                            text,
                        }
                    })
                    .collect();
                let (id, openable, path, artifact) = match f.what {
                    What::File(path) => (
                        deliverable_id(&session_id, &path),
                        openable && path.scope == PathRefScope::Project,
                        Some(path),
                        None,
                    ),
                    What::Artifact(link, title) => (
                        artifact_id(&session_id, &link),
                        links,
                        None,
                        Some(DeliverableArtifact {
                            url: link.url(),
                            title,
                        }),
                    ),
                };
                Deliverable {
                    id,
                    openable,
                    path,
                    artifact,
                    kind: f.kind,
                    format: f.ext,
                    preview: f.preview,
                    versions,
                    versions_omitted: first_rank,
                    last_at: f.last_at,
                }
            })
            .collect();
        Deliverables {
            items,
            omitted: total.saturating_sub(MAX_DELIVERABLES) as u64,
        }
    }
}

/// Why a deliverable cannot be opened.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// The path is not a clean relative path inside a visible part of the project.
    Path,
    /// The file is not there, not a regular file, a link, or leaves the folder once links are resolved.
    File,
    /// Over `OPEN_MAX_BYTES`.
    TooBig,
    /// The file carries something that changes which application opens it, or what it is to Finder (an "Open with" choice of
    /// its own, a resource fork, Finder information): it is shown in Finder, not opened.
    Override,
    /// Not an image of the format its extension says (or not an image format the conversation shows).
    NotImage,
}

/// The type of an image deliverable the conversation can show, from its extension. Never SVG: it is text that can carry scripts.
pub fn image_mime(format: &str) -> Option<DeliverableReadResultMime> {
    use DeliverableReadResultMime as M;
    Some(match format {
        "png" => M::ImagePng,
        "jpg" | "jpeg" => M::ImageJpeg,
        "gif" => M::ImageGif,
        "webp" => M::ImageWebp,
        _ => return None,
    })
}

/// A chunk of an image deliverable: `rel` under `root` (as `resolve_confined`), at most `IMAGE_MAX_BYTES`, the signature of
/// its format checked on the first bytes (`sniff_image`). Returns the size of the file and the bytes from `offset`, at most
/// `chunk` (none past the end).
pub fn read_image_chunk(
    root: &Path,
    rel: &str,
    mime: DeliverableReadResultMime,
    offset: u64,
    chunk: usize,
) -> Result<(u64, Vec<u8>), Refusal> {
    use std::io::{Read, Seek, SeekFrom};
    let file = resolve_confined(root, rel)?;
    let mut f = crate::safeio::open_regular(&file).map_err(|_| Refusal::File)?;
    let size = f.metadata().map_err(|_| Refusal::File)?.len();
    if size > IMAGE_MAX_BYTES {
        return Err(Refusal::TooBig);
    }
    let mut head = [0u8; 12];
    let n = f.read(&mut head).map_err(|_| Refusal::File)?;
    if crate::transcript::sniff_image(&head[..n]) != Some(mime.as_str()) {
        return Err(Refusal::NotImage);
    }
    f.seek(SeekFrom::Start(offset)).map_err(|_| Refusal::File)?;
    let mut out = Vec::new();
    f.take(chunk as u64)
        .read_to_end(&mut out)
        .map_err(|_| Refusal::File)?;
    Ok((size, out))
}

/// The real file of a deliverable: `rel` (a relative path the engine gave to the page, never a client's) under `root`
/// (a folder the engine already resolved). Refuses an absolute path, `..`, `.`, hidden folders and files, links (the file
/// itself, or any folder on the way that leads out of `root`), anything that is not a regular file, and a big file.
/// The check and the later `open` are two steps: a link swapped in between is a remaining risk, documented in the threat model.
pub fn resolve_confined(root: &Path, rel: &str) -> Result<PathBuf, Refusal> {
    use std::os::unix::fs::MetadataExt;
    if rel.is_empty() || rel.len() > 400 || rel.contains('\0') || rel.split('/').any(str::is_empty)
    {
        return Err(Refusal::Path);
    }
    let rel_path = Path::new(rel);
    for c in rel_path.components() {
        match c {
            Component::Normal(n) if !n.to_str().is_some_and(|s| s.starts_with('.')) => {}
            _ => return Err(Refusal::Path),
        }
    }
    let real_root = std::fs::canonicalize(root).map_err(|_| Refusal::File)?;
    let full = real_root.join(rel_path);
    let meta = std::fs::symlink_metadata(&full).map_err(|_| Refusal::File)?;
    // A second name for the file (hard link) may be a file outside the project: it cannot be told apart, so it is refused.
    if !meta.is_file() || meta.nlink() > 1 {
        return Err(Refusal::File);
    }
    let real = std::fs::canonicalize(&full).map_err(|_| Refusal::File)?;
    let inside = real.strip_prefix(&real_root).map_err(|_| Refusal::File)?;
    if inside
        .components()
        .any(|c| c.as_os_str().to_str().is_none_or(|n| n.starts_with('.')))
    {
        return Err(Refusal::File);
    }
    if meta.size() > OPEN_MAX_BYTES {
        return Err(Refusal::TooBig);
    }
    Ok(real)
}

/// Extended attributes that do not change which application opens a file nor what it is to Finder.
const PLAIN_XATTRS: [&str; 5] = [
    "com.apple.provenance",
    "com.apple.quarantine",
    "com.apple.TextEncoding",
    "com.apple.lastuseddate#PS",
    "com.apple.macl",
];

/// Before `open` hands a file to "the application the Mac chooses": the Mac must choose by the file's type only. A file can
/// carry its own choice (`com.apple.LaunchServices.OpenWith`, a resource fork, a creator code in Finder information), and
/// whoever can write in the project can set one: to an application the agent built, or to Terminal, it would run code outside
/// any sandbox at the person's click. Allow-list: any attribute that is not known to be plain refuses the opening.
pub fn check_default_open(file: &Path) -> Result<(), Refusal> {
    match xattr_names(file) {
        Ok(names)
            if names.iter().all(|n| {
                PLAIN_XATTRS.contains(&n.as_str()) || n.starts_with("com.apple.metadata:")
            }) =>
        {
            Ok(())
        }
        Ok(_) => Err(Refusal::Override),
        Err(_) => Err(Refusal::File),
    }
}

/// The names of the extended attributes of `file` (the file itself, links are not followed).
#[cfg(target_os = "macos")]
fn xattr_names(file: &Path) -> std::io::Result<Vec<String>> {
    use std::os::unix::ffi::OsStrExt;
    let c = std::ffi::CString::new(file.as_os_str().as_bytes())?;
    // SAFETY: `c` is a valid C string; a null buffer of size 0 asks for the size only.
    let n = unsafe { libc::listxattr(c.as_ptr(), std::ptr::null_mut(), 0, libc::XATTR_NOFOLLOW) };
    if n < 0 {
        return Err(std::io::Error::last_os_error());
    }
    let mut buf = vec![0u8; n as usize];
    if n > 0 {
        // SAFETY: `buf` has `buf.len()` writable bytes. A list that grew in between fails (ERANGE): refused, not retried.
        let m = unsafe {
            libc::listxattr(
                c.as_ptr(),
                buf.as_mut_ptr().cast(),
                buf.len(),
                libc::XATTR_NOFOLLOW,
            )
        };
        if m < 0 {
            return Err(std::io::Error::last_os_error());
        }
        buf.truncate(m as usize);
    }
    Ok(buf
        .split(|b| *b == 0)
        .filter(|s| !s.is_empty())
        .map(|s| String::from_utf8_lossy(s).into_owned())
        .collect())
}

/// Elsewhere there is no application choice attached to a file.
#[cfg(not(target_os = "macos"))]
fn xattr_names(_file: &Path) -> std::io::Result<Vec<String>> {
    Ok(Vec::new())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pref(p: &str) -> PathRef {
        PathRef {
            display: p.into(),
            scope: PathRefScope::Project,
            ref_: None,
        }
    }

    fn tool(
        name: &str,
        status: ToolBlockStatus,
        blocks: Vec<ContentBlock>,
        summary: Option<&str>,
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
            result: summary.map(|s| ToolBlockResult {
                is_error: false,
                summary: Some(s.into()),
                exit_code: None,
                interrupted: false,
                blocks: vec![],
                truncated: false,
                full_media: None,
            }),
        }
    }

    fn message(n: u64, mut t: ToolBlock) -> Message {
        t.ended_at = Some(n * 100);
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

    fn write(n: u64, path: &str, text: &str, summary: Option<&str>) -> Message {
        message(
            n,
            tool(
                "Write",
                ToolBlockStatus::Done,
                vec![ContentBlock::CodeBlock(CodeBlock {
                    kind: Default::default(),
                    language: None,
                    text: text.into(),
                    path: Some(pref(path)),
                    truncated: false,
                    full_media: None,
                })],
                summary,
            ),
        )
    }

    fn edit(n: u64, path: &str) -> Message {
        message(
            n,
            tool(
                "Edit",
                ToolBlockStatus::Done,
                vec![ContentBlock::DiffBlock(DiffBlock {
                    kind: LitDiff,
                    path: Some(pref(path)),
                    change: DiffBlockChange::Modify,
                    language: None,
                    added: 1,
                    removed: 1,
                    binary: false,
                    hunks: vec![DiffHunk {
                        old_start: 1,
                        old_lines: 1,
                        new_start: 1,
                        new_lines: 1,
                        lines: vec!["-a".into(), "+b".into()],
                    }],
                    truncated: false,
                    full_media: None,
                })],
                None,
            ),
        )
    }

    fn codex(
        n: u64,
        path: &str,
        change: DiffBlockChange,
        lines: &[&str],
        truncated: bool,
    ) -> Message {
        message(
            n,
            tool(
                "Edit",
                ToolBlockStatus::Done,
                vec![ContentBlock::DiffBlock(DiffBlock {
                    kind: LitDiff,
                    path: Some(pref(path)),
                    change,
                    language: None,
                    added: lines.len() as u64,
                    removed: 0,
                    binary: false,
                    hunks: vec![DiffHunk {
                        old_start: 0,
                        old_lines: 0,
                        new_start: 1,
                        new_lines: lines.len() as u64,
                        lines: lines.iter().map(|l| format!("+{l}")).collect(),
                    }],
                    truncated,
                    full_media: None,
                })],
                None,
            ),
        )
    }

    fn path(d: &Deliverable) -> &PathRef {
        d.path.as_ref().expect("a file")
    }

    fn run(messages: Vec<Message>) -> Deliverables {
        let mut b = DeliverablesBuilder::new("ses_1");
        for m in &messages {
            b.push(m);
        }
        b.finish(true, true)
    }

    #[test]
    fn classification_is_by_extension_and_place() {
        let c = |p: &str| classify_path(p).map(|(e, k, v)| (e, k.as_str(), v.as_str()));
        assert_eq!(
            c("reports/Summary.MD"),
            Some(("md".into(), "document", "markdown"))
        );
        assert_eq!(c("data/out.csv"), Some(("csv".into(), "document", "table")));
        assert_eq!(c("a/b.json"), Some(("json".into(), "document", "source")));
        assert_eq!(c("memo.pdf"), Some(("pdf".into(), "document", "none")));
        assert_eq!(c("site/index.html"), Some(("html".into(), "web", "source")));
        assert_eq!(c("art/logo.svg"), Some(("svg".into(), "image", "source")));
        assert_eq!(c("art/photo.JPG"), Some(("jpg".into(), "image", "none")));
        // Source code, unknown formats, plumbing: not deliverables.
        for p in [
            "src/main.rs",
            "script.sh",
            "archive.zip",
            "noext",
            "package.json",
            "web/tsconfig.base.json",
            "vite.config.json",
            "node_modules/x/readme.md",
            "target/doc/index.html",
            ".github/notes.md",
            "docs/.hidden.md",
            "dist/app.html",
        ] {
            assert_eq!(c(p), None, "{p}");
        }
    }

    #[test]
    fn successive_writes_are_versions_and_the_latest_is_last() {
        let r = run(vec![
            write(
                1,
                "report.md",
                "# v1",
                Some("File created successfully at: report.md"),
            ),
            write(
                2,
                "notes.txt",
                "n",
                Some("File created successfully at: notes.txt"),
            ),
            write(
                3,
                "report.md",
                "# v2",
                Some("The file report.md has been updated"),
            ),
        ]);
        assert_eq!(r.items.len(), 2);
        let report = &r.items[0];
        assert_eq!(
            path(report).display,
            "report.md",
            "the most recently written file comes first"
        );
        assert_eq!(report.versions.len(), 2);
        assert_eq!(report.versions[0].how, DeliverableVersionHow::Create);
        assert_eq!(report.versions[1].how, DeliverableVersionHow::Rewrite);
        assert_eq!(
            report.versions.iter().map(|v| v.n).collect::<Vec<_>>(),
            vec![1, 2]
        );
        assert_eq!(report.versions[0].text.as_deref(), Some("# v1"));
        assert_eq!(report.versions[1].text.as_deref(), Some("# v2"));
        assert_eq!(report.last_at, 300);
        assert_eq!(report.id, deliverable_id("ses_1", &pref("report.md")));
        assert!(report.openable);
    }

    #[test]
    fn a_rewrite_of_an_existing_document_counts_and_source_edits_do_not() {
        let r = run(vec![
            write(
                1,
                "docs/plan.md",
                "# plan",
                Some("The file docs/plan.md has been updated"),
            ),
            write(2, "src/lib.rs", "fn main() {}", Some("File created")),
            edit(3, "src/lib.rs"),
            edit(4, "never-written.md"),
        ]);
        assert_eq!(
            r.items.len(),
            1,
            "only the document; the source file and an edit of an unseen file are not deliverables"
        );
        assert_eq!(r.items[0].versions[0].how, DeliverableVersionHow::Rewrite);
    }

    #[test]
    fn an_edit_of_a_produced_file_is_a_version_without_content() {
        let r = run(vec![
            write(1, "report.md", "# v1", Some("File created")),
            edit(2, "report.md"),
        ]);
        let v = &r.items[0].versions;
        assert_eq!(v.len(), 2);
        assert_eq!(v[1].how, DeliverableVersionHow::Edit);
        assert_eq!(v[1].content, DeliverableVersionContent::Unknown);
        assert!(v[1].text.is_none());
        assert_eq!(v[0].content, DeliverableVersionContent::Full);
    }

    #[test]
    fn binary_formats_have_no_text_and_a_cut_text_says_so() {
        let mut cut = write(3, "long.md", "start", Some("File created"));
        if let Block::ToolBlock(t) = &mut cut.blocks[0] {
            if let ContentBlock::CodeBlock(c) = &mut t.input.blocks[0] {
                c.truncated = true;
            }
        }
        let r = run(vec![
            write(
                1,
                "scan.pdf",
                "%PDF-1.4 garbage \u{1}",
                Some("File created"),
            ),
            write(2, "logo.png", "\u{89}PNG", Some("File created")),
            cut,
        ]);
        let by = |p: &str| r.items.iter().find(|d| path(d).display == p).unwrap();
        for p in ["scan.pdf", "logo.png"] {
            let v = &by(p).versions[0];
            assert_eq!(
                (v.content, v.text.as_ref()),
                (DeliverableVersionContent::Unknown, None),
                "{p}"
            );
            assert_eq!(by(p).preview, DeliverablePreview::None);
        }
        assert_eq!(
            by("long.md").versions[0].content,
            DeliverableVersionContent::Cut
        );
    }

    #[test]
    fn failed_and_denied_writes_do_not_count() {
        let mut denied = write(1, "a.md", "x", None);
        let mut failed = write(2, "b.md", "x", None);
        if let Block::ToolBlock(t) = &mut denied.blocks[0] {
            t.status = ToolBlockStatus::Denied;
        }
        if let Block::ToolBlock(t) = &mut failed.blocks[0] {
            t.status = ToolBlockStatus::Failed;
        }
        assert!(run(vec![denied, failed]).items.is_empty());
    }

    #[test]
    fn codex_add_is_a_version_and_delete_removes_the_deliverable() {
        let r = run(vec![
            codex(
                1,
                "out/table.csv",
                DiffBlockChange::Create,
                &["a,b", "1,2"],
                false,
            ),
            codex(2, "out/old.md", DiffBlockChange::Create, &["# old"], false),
            codex(3, "out/old.md", DiffBlockChange::Delete, &[], false),
        ]);
        assert_eq!(r.items.len(), 1);
        let d = &r.items[0];
        assert_eq!(path(d).display, "out/table.csv");
        assert_eq!(d.versions[0].text.as_deref(), Some("a,b\n1,2"));
        assert_eq!(d.versions[0].how, DeliverableVersionHow::Create);
    }

    #[test]
    fn an_absolute_or_dotdot_path_never_goes_out_as_is() {
        let r = run(vec![
            write(
                1,
                "/Users/someone/Desktop/report.md",
                "x",
                Some("File created"),
            ),
            write(2, "../escape.md", "x", Some("File created")),
        ]);
        // The absolute one is shown by its last segments; the `..` one is not a deliverable at all.
        assert_eq!(r.items.len(), 1);
        for d in &r.items {
            assert!(
                !path(d).display.starts_with('/') && !path(d).display.contains("/.."),
                "{}",
                path(d).display
            );
            assert_eq!(path(d).scope, PathRefScope::External);
            assert!(
                !d.openable,
                "a file outside the project is shown, never opened"
            );
        }
    }

    #[test]
    fn bounds_versions_deliverables_and_text() {
        let mut ms = Vec::new();
        for n in 1..=(MAX_VERSIONS as u64 + 5) {
            ms.push(write(n, "r.md", &format!("v{n}"), Some("File created")));
        }
        let r = run(ms);
        let d = &r.items[0];
        assert_eq!(d.versions.len(), MAX_VERSIONS);
        assert_eq!(d.versions_omitted, 5);
        assert_eq!(d.versions.last().unwrap().text.as_deref(), Some("v25"));

        let mut ms = Vec::new();
        for n in 1..=(MAX_DELIVERABLES as u64 + 7) {
            ms.push(write(n, &format!("d{n}.md"), "x", Some("File created")));
        }
        let r = run(ms);
        assert_eq!(r.items.len(), MAX_DELIVERABLES);
        assert_eq!(r.omitted, 7);

        // 40 files of 32 KiB: more than the budget; the latest keep their text, the earliest are `budget`.
        let big = "x".repeat(32 * 1024);
        let ms: Vec<Message> = (1..=40)
            .map(|n| write(n, &format!("f{n}.txt"), &big, Some("File created")))
            .collect();
        let r = run(ms);
        let text: usize = r
            .items
            .iter()
            .flat_map(|d| &d.versions)
            .filter_map(|v| v.text.as_ref())
            .map(String::len)
            .sum();
        assert!(text <= TEXT_BUDGET);
        assert_eq!(
            r.items[0].versions[0].content,
            DeliverableVersionContent::Full,
            "the most recent keeps its text"
        );
        assert_eq!(
            r.items[39].versions[0].content,
            DeliverableVersionContent::Budget
        );
    }

    #[test]
    fn the_id_is_stable_per_session_and_path() {
        let a = deliverable_id("ses_1", &pref("a.md"));
        assert_eq!(a, deliverable_id("ses_1", &pref("a.md")));
        assert_ne!(a, deliverable_id("ses_2", &pref("a.md")));
        assert_ne!(a, deliverable_id("ses_1", &pref("b.md")));
        assert!(a.starts_with("dlv_") && a.len() == 20);
    }

    // --- Confinement: the one place that touches the disk. ---------------------------------------------------------

    fn scratch(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("mt-dlv-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("proj/reports")).unwrap();
        std::fs::create_dir_all(d.join("outside")).unwrap();
        d
    }

    #[test]
    fn resolve_confined_accepts_a_regular_file_inside_the_project() {
        let d = scratch("ok");
        std::fs::write(d.join("proj/reports/a.md"), "# a").unwrap();
        let real = resolve_confined(&d.join("proj"), "reports/a.md").unwrap();
        assert!(real.ends_with("proj/reports/a.md"));
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn resolve_confined_refuses_paths_that_leave_or_hide() {
        let d = scratch("paths");
        let root = d.join("proj");
        std::fs::write(d.join("outside/secret.md"), "s").unwrap();
        std::fs::write(root.join("reports/a.md"), "a").unwrap();
        std::fs::create_dir_all(root.join(".hidden")).unwrap();
        std::fs::write(root.join(".hidden/h.md"), "h").unwrap();
        std::fs::write(root.join(".env.md"), "e").unwrap();
        let outside_abs = d.join("outside/secret.md");
        for rel in [
            "../outside/secret.md",
            "reports/../../outside/secret.md",
            outside_abs.to_str().unwrap(),
            "/etc/hosts",
            "./reports/a.md",
            ".hidden/h.md",
            ".env.md",
            "reports//a.md",
            "",
            "reports/a.md\0",
        ] {
            assert!(
                resolve_confined(&root, rel).is_err(),
                "{rel:?} must be refused"
            );
        }
        assert_eq!(
            resolve_confined(&root, "reports/missing.md"),
            Err(Refusal::File)
        );
        assert_eq!(
            resolve_confined(&root, "reports"),
            Err(Refusal::File),
            "a folder is not a file"
        );
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn resolve_confined_refuses_links() {
        use std::os::unix::fs::symlink;
        let d = scratch("links");
        let root = d.join("proj");
        std::fs::write(d.join("outside/secret.md"), "s").unwrap();
        symlink(d.join("outside/secret.md"), root.join("reports/leak.md")).unwrap();
        symlink(d.join("outside"), root.join("linked")).unwrap();
        std::fs::write(root.join("reports/ok.md"), "ok").unwrap();
        symlink(root.join("reports/ok.md"), root.join("alias.md")).unwrap();
        assert_eq!(
            resolve_confined(&root, "reports/leak.md"),
            Err(Refusal::File),
            "a file link, even to a file"
        );
        assert_eq!(
            resolve_confined(&root, "alias.md"),
            Err(Refusal::File),
            "a link is refused even inside the project"
        );
        assert_eq!(
            resolve_confined(&root, "linked/secret.md"),
            Err(Refusal::File),
            "a folder link that leaves the project"
        );
        // A folder link that stays inside the project is fine.
        symlink(root.join("reports"), root.join("shortcut")).unwrap();
        assert!(resolve_confined(&root, "shortcut/ok.md").is_ok());
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn an_image_is_read_only_if_its_bytes_match_its_format() {
        use DeliverableReadResultMime as M;
        let d = scratch("image");
        let root = d.join("proj");
        let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
        png.extend_from_slice(&[7u8; 100]);
        std::fs::write(root.join("reports/chart.png"), &png).unwrap();
        std::fs::write(root.join("reports/fake.png"), "<svg onload=alert(1)>").unwrap();
        let (size, first) =
            read_image_chunk(&root, "reports/chart.png", M::ImagePng, 0, 64).unwrap();
        assert_eq!((size, first.len()), (108, 64));
        let (_, rest) = read_image_chunk(&root, "reports/chart.png", M::ImagePng, 64, 64).unwrap();
        assert_eq!(rest.len(), 44);
        assert_eq!(
            read_image_chunk(&root, "reports/fake.png", M::ImagePng, 0, 64),
            Err(Refusal::NotImage)
        );
        assert_eq!(
            read_image_chunk(&root, "reports/chart.png", M::ImageJpeg, 0, 64),
            Err(Refusal::NotImage),
            "the signature of the format the extension says"
        );
        assert_eq!(
            read_image_chunk(&root, "reports/chart.png", M::ImagePng, 109, 64),
            Ok((108, vec![])),
            "past the end: nothing"
        );
        assert_eq!(
            read_image_chunk(&root, "../outside/x.png", M::ImagePng, 0, 64),
            Err(Refusal::Path)
        );
        assert_eq!(image_mime("svg"), None, "never SVG");
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn resolve_confined_refuses_a_hard_link() {
        let d = scratch("hardlink");
        let root = d.join("proj");
        std::fs::write(d.join("outside/secret.md"), "s").unwrap();
        std::fs::hard_link(d.join("outside/secret.md"), root.join("reports/copy.md")).unwrap();
        assert_eq!(
            resolve_confined(&root, "reports/copy.md"),
            Err(Refusal::File)
        );
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[cfg(target_os = "macos")]
    fn set_xattr(file: &Path, name: &str, value: &[u8]) {
        use std::os::unix::ffi::OsStrExt;
        let f = std::ffi::CString::new(file.as_os_str().as_bytes()).unwrap();
        let n = std::ffi::CString::new(name).unwrap();
        let r = unsafe {
            libc::setxattr(
                f.as_ptr(),
                n.as_ptr(),
                value.as_ptr().cast(),
                value.len(),
                0,
                0,
            )
        };
        assert_eq!(r, 0, "setxattr {name}");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn default_open_refuses_a_file_that_chooses_its_application() {
        let d = scratch("xattr");
        let plain = d.join("proj/reports/plain.md");
        std::fs::write(&plain, "# a").unwrap();
        assert_eq!(check_default_open(&plain), Ok(()));
        set_xattr(&plain, "com.apple.TextEncoding", b"utf-8;134217984");
        set_xattr(&plain, "com.apple.metadata:kMDItemWhereFroms", b"x");
        assert_eq!(check_default_open(&plain), Ok(()), "plain attributes");
        for name in [
            "com.apple.LaunchServices.OpenWith",
            "com.apple.ResourceFork",
            "com.apple.FinderInfo",
            "org.example.unknown",
        ] {
            let f = d.join("proj/reports/chosen.md");
            std::fs::write(&f, "# b").unwrap();
            // Finder information: a type and a creator code (an all-zero one is not stored).
            let mut finder = [0u8; 32];
            finder[..8].copy_from_slice(b"TEXTttxt");
            let value: &[u8] = if name == "com.apple.FinderInfo" {
                &finder
            } else {
                b"x"
            };
            set_xattr(&f, name, value);
            assert_eq!(check_default_open(&f), Err(Refusal::Override), "{name}");
            std::fs::remove_file(&f).unwrap();
        }
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn resolve_confined_refuses_what_is_not_a_regular_file() {
        let d = scratch("special");
        let root = d.join("proj");
        let fifo = root.join("pipe.md");
        let c = std::ffi::CString::new(fifo.to_str().unwrap()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(c.as_ptr(), 0o600) }, 0);
        assert_eq!(resolve_confined(&root, "pipe.md"), Err(Refusal::File));
        std::fs::remove_dir_all(&d).unwrap();
    }

    // ---- Artifacts --------------------------------------------------------------------------------------------------

    const A: &str = "https://claude.ai/artifact/Ab3dEf6hIj9kLm2nOp5qRs";
    const B: &str = "https://claude.ai/code/artifact/0f8e1c2a-4b6d-4e9f-8a1b-2c3d4e5f6a7b";

    /// A synthetic `Artifact` call: its input (JSON, as the transcript reader keeps it) and the text of its result.
    fn artifact(n: u64, input: &str, result: &str, status: ToolBlockStatus) -> Message {
        let mut t = tool(
            "Artifact",
            status,
            vec![ContentBlock::CodeBlock(CodeBlock {
                kind: Default::default(),
                language: Some("json".into()),
                text: input.into(),
                path: None,
                truncated: false,
                full_media: None,
            })],
            None,
        );
        t.result = Some(ToolBlockResult {
            is_error: false,
            summary: None,
            exit_code: None,
            interrupted: false,
            blocks: vec![ContentBlock::TextBlock(TextBlock {
                kind: Default::default(),
                format: TextBlockFormat::Plain,
                text: result.into(),
                truncated: false,
                full_media: None,
            })],
            truncated: false,
            full_media: None,
        });
        message(n, t)
    }

    fn published(n: u64, input: &str, link: &str) -> Message {
        artifact(
            n,
            input,
            &format!("Published page.html at {link} (Version {n}, version id {n}-a)"),
            ToolBlockStatus::Done,
        )
    }

    #[test]
    fn an_artifact_is_one_deliverable_with_a_version_per_publication() {
        let r = run(vec![
            published(1, r#"{"file_path":"page.html","title":"First title"}"#, A),
            write(
                2,
                "notes.md",
                "# n",
                Some("File created successfully at: notes.md"),
            ),
            published(3, &format!(r#"{{"url":"{A}","file_path":"page.html"}}"#), A),
            published(4, &format!(r#"{{"url":"{A}","title":"Latest title"}}"#), A),
        ]);
        assert_eq!(r.items.len(), 2);
        let a = &r.items[0];
        assert_eq!(a.kind, DeliverableKind::Artifact);
        assert_eq!(a.path, None);
        assert_eq!(a.format, "");
        assert_eq!(a.preview, DeliverablePreview::None);
        assert!(a.openable);
        let art = a.artifact.as_ref().unwrap();
        assert_eq!(art.url, A);
        assert_eq!(art.title.as_deref(), Some("Latest title"));
        let how: Vec<_> = a.versions.iter().map(|v| v.how).collect();
        assert_eq!(
            how,
            [
                DeliverableVersionHow::Create,
                DeliverableVersionHow::Rewrite,
                DeliverableVersionHow::Rewrite
            ]
        );
        assert!(a
            .versions
            .iter()
            .all(|v| v.content == DeliverableVersionContent::Unknown && v.text.is_none()));
        assert_eq!(a.last_at, 400);
        assert_eq!(path(&r.items[1]).display, "notes.md");
        assert_eq!(r.items[1].artifact, None);
        // The id depends on the session and the link only, and never matches a file's.
        let again = run(vec![published(9, "{}", A)]);
        assert_eq!(again.items[0].id, a.id);
        assert_ne!(a.id, r.items[1].id);
        assert!(a.id.starts_with("dlv_") && a.id.len() == 20);
    }

    #[test]
    fn a_title_survives_a_publication_without_one_and_two_links_are_two_deliverables() {
        let r = run(vec![
            published(1, r#"{"title":"Board"}"#, A),
            published(2, &format!(r#"{{"url":"{A}"}}"#), A),
            published(3, "{}", B),
        ]);
        assert_eq!(r.items.len(), 2);
        assert_eq!(r.items[0].artifact.as_ref().unwrap().url, B);
        assert_eq!(r.items[0].artifact.as_ref().unwrap().title, None);
        assert_eq!(
            r.items[1].artifact.as_ref().unwrap().title.as_deref(),
            Some("Board")
        );
        assert_eq!(r.items[1].versions.len(), 2);
    }

    #[test]
    fn a_page_first_seen_as_an_update_is_a_new_version_and_a_deleted_one_goes() {
        let r = run(vec![published(1, &format!(r#"{{"url":"{A}"}}"#), A)]);
        assert_eq!(r.items[0].versions[0].how, DeliverableVersionHow::Rewrite);
        let r = run(vec![
            published(1, "{}", A),
            published(2, "{}", B),
            artifact(
                3,
                &format!(r#"{{"action":"delete","url":"{A}"}}"#),
                "Deleted.",
                ToolBlockStatus::Done,
            ),
        ]);
        assert_eq!(r.items.len(), 1);
        assert_eq!(r.items[0].artifact.as_ref().unwrap().url, B);
        // Published again after its deletion: a new one.
        let r = run(vec![
            published(1, "{}", A),
            artifact(
                2,
                &format!(r#"{{"action":"delete","url":"{A}"}}"#),
                "",
                ToolBlockStatus::Done,
            ),
            published(3, "{}", A),
        ]);
        assert_eq!(r.items.len(), 1);
        assert_eq!(r.items[0].versions.len(), 1);
        assert_eq!(r.items[0].versions[0].how, DeliverableVersionHow::Create);
    }

    #[test]
    fn hostile_or_foreign_links_are_not_artifacts() {
        let r = run(vec![
            artifact(
                1,
                "{}",
                "Published at http://claude.ai/artifact/Ab3dEf6hIj9kLm2nOp5qRs",
                ToolBlockStatus::Done,
            ),
            artifact(
                2,
                "{}",
                "Published at https://claude.ai.evil.com/artifact/Ab3dEf6hIj9kLm2nOp5qRs",
                ToolBlockStatus::Done,
            ),
            artifact(
                3,
                "{}",
                "Published at https://claude.ai@evil.com/artifact/Ab3dEf6hIj9kLm2nOp5qRs",
                ToolBlockStatus::Done,
            ),
            artifact(
                4,
                "{}",
                "Published at https://evil.com/claude.ai/artifact/Ab3dEf6hIj9kLm2nOp5qRs",
                ToolBlockStatus::Done,
            ),
            artifact(
                5,
                "{}",
                "Published at https://claude.ai/artifact/Ab3dEf6hIj9kLm2nOp5qRs/../../logout",
                ToolBlockStatus::Done,
            ),
            artifact(
                6,
                "{}",
                "Published at https://claude.ai/artifact/Ab3dEf6hIj9kLm2nOp5qRs\u{202e}",
                ToolBlockStatus::Done,
            ),
            artifact(
                7,
                "{}",
                &format!(
                    "Published at https://claude.ai/artifact/{}",
                    "a".repeat(200)
                ),
                ToolBlockStatus::Done,
            ),
            // What other actions print are pages this session did not publish.
            artifact(8, r#"{"action":"list"}"#, A, ToolBlockStatus::Done),
            artifact(
                9,
                r#"{"action":"quickstart","intent":"other"}"#,
                &format!("start from the type {A}"),
                ToolBlockStatus::Done,
            ),
            artifact(10, "{}", A, ToolBlockStatus::Failed),
            // A tool of another name printing the same link.
            message(11, tool("WebFetch", ToolBlockStatus::Done, vec![], Some(A))),
        ]);
        assert!(
            r.items.is_empty(),
            "{:?}",
            r.items.iter().map(|d| &d.artifact).collect::<Vec<_>>()
        );
    }

    #[test]
    fn a_demo_artifact_cannot_be_opened() {
        let mut b = DeliverablesBuilder::listing("ses_1");
        b.push(&published(1, "{}", A));
        b.push(&write(2, "a.md", "# a", None));
        let r = b.finish(true, false);
        let (art, file): (Vec<&Deliverable>, Vec<&Deliverable>) = r
            .items
            .iter()
            .partition(|d| d.kind == DeliverableKind::Artifact);
        assert!(!art[0].openable, "an artifact of a demo");
        assert!(file[0].openable, "a file of the project");
    }
}
