//! Demo messages, built from the hand-written runs of `conversations.rs`: a session opens the run its seed picks, then the
//! following ones in turn, so reading again gives the same bytes whatever the number of messages. Also the replies to what is
//! typed in demo mode, and the pull request the first run opens. Everything is marked "simulation".
use super::conversations::B::{self, Code, Diff, File, Img, Note, Th, Tool, T};
use super::conversations::{DEMO_REPLIES, DEMO_SCENARIOS};
use super::media::demo_media;
use super::{demo_text, demo_tool_id, resolve, DemoRun, Rng};
use shelltown_core::label::{Label, LocalText, Locale};
use shelltown_core::protocol::*;
use shelltown_core::tools::classify_tool;

/// The instant the demo conversations start.
pub(super) const DEMO_EPOCH_MS: u64 = 1_793_689_200_000;

/// The media reference of a demo image or file.
fn media_ref(id: &str) -> Option<MediaRef> {
    demo_media(id).map(|(media, _)| media)
}

fn demo_path(display: &str) -> PathRef {
    PathRef {
        display: display.to_string(),
        scope: PathRefScope::Project,
        ref_: None,
    }
}

fn code_block(lang: &str, text: &str) -> CodeBlock {
    CodeBlock {
        kind: LitCode,
        language: (!lang.is_empty()).then(|| lang.to_string()),
        text: text.to_string(),
        path: None,
        truncated: false,
        full_media: None,
    }
}

fn diff_block(path: &str, lang: &str, start: u64, lines: &str) -> DiffBlock {
    let lines: Vec<String> = lines.split('\n').map(str::to_string).collect();
    let added = lines.iter().filter(|l| l.starts_with('+')).count() as u64;
    let removed = lines.iter().filter(|l| l.starts_with('-')).count() as u64;
    let total = lines.len() as u64;
    DiffBlock {
        kind: LitDiff,
        path: Some(demo_path(path)),
        change: DiffBlockChange::Modify,
        language: Some(lang.to_string()),
        added,
        removed,
        binary: false,
        hunks: vec![DiffHunk {
            old_start: start,
            old_lines: total - added,
            new_start: start,
            new_lines: total - removed,
            lines,
        }],
        truncated: false,
        full_media: None,
    }
}

fn content_block(b: &B, locale: Locale) -> Option<ContentBlock> {
    Some(match b {
        T(text) => ContentBlock::TextBlock(TextBlock {
            kind: LitText,
            format: TextBlockFormat::Markdown,
            text: resolve(text, locale),
            truncated: false,
            full_media: None,
        }),
        Code(lang, text) => ContentBlock::CodeBlock(code_block(lang, &resolve(text, locale))),
        Diff(path, lang, start, lines) => {
            ContentBlock::DiffBlock(diff_block(path, lang, *start, lines))
        }
        Img(id, alt) => ContentBlock::ImageBlock(ImageBlock {
            kind: LitImage,
            state: ImageBlockState::Available,
            media: media_ref(id),
            alt: Some(resolve(alt, locale)),
            remote_host: None,
        }),
        _ => return None,
    })
}

fn build_block(
    b: &B,
    session_id: &str,
    ordinal: u64,
    index: usize,
    at: u64,
    human: bool,
    locale: Locale,
) -> Block {
    match b {
        // What the person writes is shown as is, without Markdown: no code pills in their sentences.
        T(text) => Block::TextBlock(TextBlock {
            kind: LitText,
            format: if human {
                TextBlockFormat::Plain
            } else {
                TextBlockFormat::Markdown
            },
            text: if human {
                resolve(text, locale).replace('`', "")
            } else {
                resolve(text, locale)
            },
            truncated: false,
            full_media: None,
        }),
        Th(text) => Block::ThinkingBlock(ThinkingBlock {
            kind: LitThinking,
            text: resolve(text, locale),
        }),
        Code(lang, text) => Block::CodeBlock(code_block(lang, &resolve(text, locale))),
        Diff(path, lang, start, lines) => Block::DiffBlock(diff_block(path, lang, *start, lines)),
        Img(id, alt) => Block::ImageBlock(ImageBlock {
            kind: LitImage,
            state: ImageBlockState::Available,
            media: media_ref(id),
            alt: Some(resolve(alt, locale)),
            remote_host: None,
        }),
        File(name, id) => Block::FileBlock(FileBlock {
            kind: LitFile,
            state: FileBlockState::Available,
            name: Some((*name).to_string()),
            media: media_ref(id),
            path: None,
        }),
        Note(level, text) => Block::NoticeBlock(NoticeBlock {
            kind: LitNotice,
            level: *level,
            label: Label {
                code: "notice.demo".to_string(),
                text: Some(resolve(text, locale)),
                params: None,
            },
        }),
        Tool(name, summary, input, out_summary, out, exit, failed, ms) => {
            let class = classify_tool(name);
            let mcp_server = name
                .strip_prefix("mcp__")
                .and_then(|rest| rest.split("__").next())
                .map(str::to_string);
            let hash = session_id.bytes().fold(ordinal, |h, b| {
                h.wrapping_mul(31).wrapping_add(u64::from(b))
            });
            Block::ToolBlock(ToolBlock {
                kind: LitTool,
                tool_use_id: Some(format!("toolu_demo{hash:x}_{index}")),
                tool_id: Some(demo_tool_id(name)),
                name: (*name).to_string(),
                label: LocalText::tool(name),
                icon: class.icon,
                mcp_server,
                status: if *failed {
                    ToolBlockStatus::Failed
                } else {
                    ToolBlockStatus::Done
                },
                started_at: Some(at),
                ended_at: Some(at + ms),
                duration_ms: Some(*ms),
                output_timing: ToolBlockOutputTiming::FinalOnly,
                input: ToolBlockInput {
                    summary: Some(resolve(summary, locale)),
                    blocks: input
                        .iter()
                        .filter_map(|b| content_block(b, locale))
                        .map(|c| match c {
                            // A `Write` carries the path of the file it writes, as the real transcript does.
                            ContentBlock::CodeBlock(mut code) if *name == "Write" => {
                                code.path = Some(demo_path(summary));
                                ContentBlock::CodeBlock(code)
                            }
                            other => other,
                        })
                        .collect(),
                },
                result: Some(ToolBlockResult {
                    is_error: *failed,
                    summary: Some(resolve(out_summary, locale)),
                    exit_code: *exit,
                    interrupted: false,
                    blocks: out
                        .iter()
                        .filter_map(|b| content_block(b, locale))
                        .collect(),
                    truncated: false,
                    full_media: None,
                }),
            })
        }
    }
}

fn session_hash(session_id: &str, seed: u64) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325 ^ seed;
    for b in session_id.as_bytes() {
        hash = (hash ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

/// Run that this session opens, and whose title carries the name.
fn scenario_of(session_id: &str, seed: u64) -> usize {
    ((session_hash(session_id, seed) >> 17) % DEMO_SCENARIOS.len() as u64) as usize
}

pub(super) fn scenario_title(session_id: &str, seed: u64, locale: Locale) -> String {
    demo_text(DEMO_SCENARIOS[scenario_of(session_id, seed)].title, locale)
}

/// Which run and which step for this rank. Runs follow one another starting from the session's own, in order.
fn locate(session_id: &str, seed: u64, ordinal: u64) -> (usize, usize) {
    let n = DEMO_SCENARIOS.len();
    let total: u64 = DEMO_SCENARIOS.iter().map(|s| s.steps.len() as u64).sum();
    let cycle = ordinal / total;
    let mut pos = (ordinal % total) as usize;
    let first = scenario_of(session_id, seed) + cycle as usize;
    for i in 0..n {
        let s = (first + i) % n;
        let len = DEMO_SCENARIOS[s].steps.len();
        if pos < len {
            return (s, pos);
        }
        pos -= len;
    }
    (0, 0)
}

/// The state of the pull request the first demo conversation opens, as `gh pr view` would have reported it (issue #38). Drawn by
/// the code: a demo never runs `gh` nor reaches GitHub.
pub(crate) fn demo_pull_request(locale: Locale) -> PullRequestInfo {
    let t = |code: &str| demo_text(code, locale);
    let check = |name: &str, status| PullRequestCheck {
        name: name.to_string(),
        status,
    };
    let at = |minutes: u64| Some(DEMO_EPOCH_MS + minutes * 60_000);
    PullRequestInfo {
        state: PullRequestInfoState::Open,
        is_draft: false,
        title: t("demo.pr.title"),
        review_decision: Some(PullRequestInfoReviewDecision::ChangesRequested),
        mergeable: Some(PullRequestInfoMergeable::Mergeable),
        checks: vec![
            check("build", PullRequestCheckStatus::Passed),
            check("lint", PullRequestCheckStatus::Passed),
            check("unit tests", PullRequestCheckStatus::Failed),
            check("e2e", PullRequestCheckStatus::Pending),
            check("docs preview", PullRequestCheckStatus::Skipped),
        ],
        checks_omitted: 0,
        comments: vec![
            PullRequestComment {
                id: "r1".into(),
                kind: PullRequestCommentKind::Review,
                review_state: Some(PullRequestCommentReviewState::ChangesRequested),
                author: "mreyes".into(),
                at: at(95),
                body: t("demo.pr.review"),
                truncated: false,
            },
            PullRequestComment {
                id: "c2".into(),
                kind: PullRequestCommentKind::Comment,
                review_state: None,
                author: "lchen".into(),
                at: at(130),
                body: t("demo.pr.comment"),
                truncated: false,
            },
        ],
        comments_omitted: 0,
    }
}

/// Simulated message of a conversation, derived from the seed and its position: no real content, reading again gives the same
/// bytes. The text is hand-written (`DEMO_SCENARIOS`), the images are drawn by `demo_media`.
pub(crate) fn demo_message(session_id: &str, seed: u64, locale: Locale, ordinal: u64) -> Message {
    let (scenario, step) = locate(session_id, seed, ordinal);
    let step = &DEMO_SCENARIOS[scenario].steps[step];
    let human = step.human;
    let at = DEMO_EPOCH_MS + ordinal * 45_000;
    let blocks: Vec<Block> = step
        .blocks
        .iter()
        .enumerate()
        .map(|(i, b)| {
            build_block(
                b,
                session_id,
                ordinal,
                i,
                at + 400 * i as u64,
                human,
                locale,
            )
        })
        .collect();
    let span: u64 = step
        .blocks
        .iter()
        .map(|b| {
            if let Tool(.., ms) = b {
                (*ms).min(20_000)
            } else {
                1_500
            }
        })
        .sum();
    let by_team_member = !human && session_id == "ses_demo0001" && ordinal % 6 == 4;
    Message {
        id: format!(
            "msg_demo{}_{ordinal}",
            session_id.trim_start_matches("ses_")
        ),
        session_id: session_id.to_string(),
        rev: 1,
        ordinal,
        role: if human {
            MessageRole::Human
        } else {
            MessageRole::Assistant
        },
        origin: MessageOrigin::Simulation,
        author: MessageAuthor {
            kind: if human {
                MessageAuthorKind::Human
            } else if by_team_member {
                MessageAuthorKind::Subagent
            } else {
                MessageAuthorKind::Agent
            },
            principal_id: None,
            label: None,
        },
        // In the team session, one message in six is from the "demo-team-2" assistant: the chat says which one is speaking.
        subagent_id: by_team_member.then(|| "demo-team-2".to_string()),
        created_at: at,
        completed_at: Some(at + if human { 0 } else { span }),
        status: MessageStatus::Complete,
        delivery: None,
        model: if human {
            None
        } else {
            Some("demo-model".to_string())
        },
        usage: None,
        redactions: 0,
        blocks,
    }
}

/// Simulated conversation of an assistant of the demo team: six messages derived from the seed, signed by it.
pub(crate) fn demo_subagent_messages(
    session_id: &str,
    subagent_id: &str,
    seed: u64,
    locale: Locale,
) -> Vec<Message> {
    (0..6)
        .map(|ordinal| {
            let mut m = demo_message(session_id, seed, locale, ordinal);
            m.id = format!(
                "msg_demo{}_{subagent_id}_{ordinal}",
                session_id.trim_start_matches("ses_")
            );
            m.subagent_id = Some(subagent_id.to_string());
            m.author.kind = MessageAuthorKind::Subagent;
            m
        })
        .collect()
}

impl DemoRun {
    /// Text of a simulated reply: one hand-written reply, or several in a row for a long reply.
    pub fn words(rng: &mut Rng, chars: usize, locale: Locale) -> String {
        let n = DEMO_REPLIES.len() as u64;
        let mut index = rng.below(n);
        let mut out = resolve(DEMO_REPLIES[index as usize], locale);
        while out.len() < chars.saturating_sub(1_000) {
            index = (index + 1 + rng.below(n - 1)) % n;
            out.push_str("\n\n---\n\n");
            out.push_str(&resolve(DEMO_REPLIES[index as usize], locale));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn demo_messages_are_deterministic_and_have_the_announced_mix() {
        assert_eq!(
            demo_message("ses_demo0000", 42, Locale::En, 7),
            demo_message("ses_demo0000", 42, Locale::En, 7)
        );
        assert_ne!(
            demo_message("ses_demo0000", 42, Locale::En, 7),
            demo_message("ses_demo0000", 43, Locale::En, 7)
        );
        let mut kinds: std::collections::BTreeMap<&str, u32> = Default::default();
        for i in 0..1_000 {
            for block in &demo_message("ses_demo0000", 42, Locale::En, i).blocks {
                let k = match block {
                    Block::TextBlock(_) => "text",
                    Block::ThinkingBlock(_) => "thinking",
                    Block::CodeBlock(_) => "code",
                    Block::DiffBlock(_) => "diff",
                    Block::ToolBlock(_) => "tool",
                    Block::ImageBlock(_) => "image",
                    Block::FileBlock(_) => "file",
                    Block::NoticeBlock(_) => "notice",
                    _ => "other",
                };
                *kinds.entry(k).or_default() += 1;
            }
        }
        for k in [
            "text", "thinking", "code", "diff", "tool", "image", "file", "notice",
        ] {
            assert!(kinds.get(k).copied().unwrap_or(0) >= 5, "{k}: {kinds:?}");
        }
        assert!(!kinds.contains_key("other"));
    }

    /// The simulated pull request speaks every language, and no code leaks.
    #[test]
    fn the_simulated_pull_request_speaks_every_language() {
        let english = serde_json::to_string(&demo_pull_request(Locale::En)).unwrap();
        for locale in Locale::ALL {
            let text = serde_json::to_string(&demo_pull_request(locale)).unwrap();
            assert!(!text.contains("demo."), "{}: a code leaks", locale.as_str());
            assert!(
                locale == Locale::En || text != english,
                "{}",
                locale.as_str()
            );
        }
    }

    #[test]
    fn every_conversation_opens_with_the_person_and_matches_its_title() {
        for n in 0..40u64 {
            let id = format!("ses_demo{n:04}");
            let first = demo_message(&id, 7, Locale::En, 0);
            assert_eq!(first.role, MessageRole::Human, "{id}");
            let (scenario, step) = locate(&id, 7, 0);
            assert_eq!((scenario, step), (scenario_of(&id, 7), 0));
            assert_eq!(
                demo_text(DEMO_SCENARIOS[scenario].title, Locale::En),
                scenario_title(&id, 7, Locale::En)
            );
        }
        // All ten runs are used, and the loop never goes out of the array.
        let used: std::collections::BTreeSet<usize> = (0..200)
            .map(|n| scenario_of(&format!("ses_demo{n:04}"), 3))
            .collect();
        assert_eq!(used.len(), DEMO_SCENARIOS.len());
        for ordinal in [0, 1, 63, 64, 65, 9_999, 123_456] {
            let _ = demo_message("ses_demo0001", 1, Locale::En, ordinal);
        }
    }

    #[test]
    fn replies_are_real_sentences_and_streams_stay_valid_utf8() {
        let mut rng = Rng::new(5);
        for _ in 0..50 {
            let short = DemoRun::words(&mut rng, 400, Locale::En);
            assert!(
                short.contains(' ') && short.len() > 100 && short.len() < 1_500,
                "{short}"
            );
        }
        let long = DemoRun::words(&mut rng, 4_000, Locale::En);
        assert!(long.len() >= 3_000);
    }

    #[test]
    fn demo_conversations_have_no_noise_words_and_no_emoji() {
        for i in 0..300 {
            let m = demo_message("ses_demo0002", 9, Locale::En, i);
            let json = serde_json::to_string(&m).unwrap();
            assert!(!json.contains("le moteur lit chaque ligne"), "{json}");
            assert!(
                json.chars().all(|c| (c as u32) < 0x1_0000
                    && !('\u{2600}'..='\u{26ff}').contains(&c)
                    && c != '\u{2728}'),
                "emoji or symbol outside text: {json}"
            );
            assert_eq!(m.origin, MessageOrigin::Simulation);
        }
    }
}
