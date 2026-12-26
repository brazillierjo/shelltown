//! A message's size bound (`limits.maxMessageBytes`): its heaviest block is halved until the message fits.
use super::clip_text;
use crate::protocol::{Block, ContentBlock, Message};

/// Size of a message before it is cut (`welcome.limits.maxMessageBytes`).
pub const MAX_MESSAGE_BYTES: usize = 256 * 1024;

fn text_weight(block: &Block) -> usize {
    match block {
        Block::TextBlock(t) => t.text.len(),
        Block::ThinkingBlock(t) => t.text.len(),
        Block::ToolBlock(t) => {
            let in_w: usize = t.input.blocks.iter().map(content_weight).sum();
            let out_w: usize = t
                .result
                .as_ref()
                .map_or(0, |r| r.blocks.iter().map(content_weight).sum());
            in_w + out_w
        }
        _ => 0,
    }
}

fn content_weight(block: &ContentBlock) -> usize {
    match block {
        ContentBlock::TextBlock(t) => t.text.len(),
        ContentBlock::CodeBlock(c) => c.text.len(),
        ContentBlock::DiffBlock(d) => d
            .hunks
            .iter()
            .flat_map(|h| h.lines.iter())
            .map(String::len)
            .sum(),
        _ => 0,
    }
}

fn halve_content(block: &mut ContentBlock) {
    match block {
        ContentBlock::TextBlock(t) => {
            t.text = clip_text(&t.text, t.text.len() / 2).0;
            t.truncated = true;
        }
        ContentBlock::CodeBlock(c) => {
            c.text = clip_text(&c.text, c.text.len() / 2).0;
            c.truncated = true;
        }
        ContentBlock::DiffBlock(d) => {
            for h in &mut d.hunks {
                let keep = h.lines.len() / 2;
                h.lines.truncate(keep);
            }
            d.truncated = true;
        }
        _ => {}
    }
}

/// A message stays under `limits.maxMessageBytes`: the heaviest block is cut until it fits.
pub fn clamp_message(message: &mut Message) {
    for _ in 0..16 {
        let total: usize = message.blocks.iter().map(text_weight).sum();
        if total <= MAX_MESSAGE_BYTES - MAX_MESSAGE_BYTES / 8 {
            return;
        }
        let Some(index) =
            (0..message.blocks.len()).max_by_key(|i| text_weight(&message.blocks[*i]))
        else {
            return;
        };
        match &mut message.blocks[index] {
            Block::TextBlock(t) => {
                t.text = clip_text(&t.text, t.text.len() / 2).0;
                t.truncated = true;
            }
            Block::ThinkingBlock(t) => t.text = clip_text(&t.text, t.text.len() / 2).0,
            Block::ToolBlock(t) => {
                for b in &mut t.input.blocks {
                    halve_content(b);
                }
                if let Some(r) = &mut t.result {
                    for b in &mut r.blocks {
                        halve_content(b);
                    }
                    r.truncated = true;
                }
            }
            _ => {}
        }
    }
}
