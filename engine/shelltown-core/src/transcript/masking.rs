//! Secrets masked in every text of a message before the database and before a client, and the text a search indexes.
use crate::neutralize::mask_secrets;
use crate::protocol::{Block, ContentBlock, Message};

fn mask_in_place(text: &mut String, count: &mut u64) {
    let masked = mask_secrets(text);
    if masked.count > 0 {
        *count += masked.count;
        *text = masked.text;
    }
}

fn mask_option(text: &mut Option<String>, count: &mut u64) {
    if let Some(t) = text {
        mask_in_place(t, count);
    }
}

fn mask_content(block: &mut ContentBlock, count: &mut u64) {
    match block {
        ContentBlock::TextBlock(t) => mask_in_place(&mut t.text, count),
        ContentBlock::CodeBlock(c) => mask_in_place(&mut c.text, count),
        ContentBlock::DiffBlock(d) => {
            for hunk in &mut d.hunks {
                for line in &mut hunk.lines {
                    mask_in_place(line, count);
                }
            }
        }
        ContentBlock::ImageBlock(i) => mask_option(&mut i.alt, count),
        ContentBlock::FileBlock(f) => mask_option(&mut f.name, count),
        ContentBlock::UnsupportedBlock(_) => {}
    }
}

/// Masks all the texts of a message and adds the count to `redactions`. Idempotent. This is the only place a
/// message goes through before the database and before a client. Never on the decision channel.
pub fn mask_message(message: &mut Message) {
    let mut count = 0;
    for block in &mut message.blocks {
        match block {
            Block::TextBlock(t) => mask_in_place(&mut t.text, &mut count),
            Block::ThinkingBlock(t) => mask_in_place(&mut t.text, &mut count),
            Block::CodeBlock(c) => mask_in_place(&mut c.text, &mut count),
            Block::DiffBlock(d) => {
                for hunk in &mut d.hunks {
                    for line in &mut hunk.lines {
                        mask_in_place(line, &mut count);
                    }
                }
            }
            Block::ImageBlock(i) => mask_option(&mut i.alt, &mut count),
            Block::FileBlock(f) => mask_option(&mut f.name, &mut count),
            Block::ToolBlock(t) => {
                mask_option(&mut t.input.summary, &mut count);
                for b in &mut t.input.blocks {
                    mask_content(b, &mut count);
                }
                if let Some(result) = &mut t.result {
                    mask_option(&mut result.summary, &mut count);
                    for b in &mut result.blocks {
                        mask_content(b, &mut count);
                    }
                }
            }
            Block::PermissionBlock(p) => mask_in_place(&mut p.permission.summary, &mut count),
            Block::NoticeBlock(_) | Block::UnsupportedBlock(_) => {}
        }
    }
    message.redactions += count;
}

/// Text indexed for search: what a person reads.
pub fn search_text(message: &Message) -> String {
    let mut out = String::new();
    let mut push = |s: &str| {
        if !s.is_empty() {
            if !out.is_empty() {
                out.push('\n');
            }
            out.push_str(s);
        }
    };
    for block in &message.blocks {
        match block {
            Block::TextBlock(t) => push(&t.text),
            Block::CodeBlock(c) => push(&c.text),
            Block::ToolBlock(t) => {
                if let Some(s) = &t.input.summary {
                    push(s);
                }
                if let Some(r) = &t.result {
                    if let Some(s) = &r.summary {
                        push(s);
                    }
                }
            }
            _ => {}
        }
    }
    out
}
