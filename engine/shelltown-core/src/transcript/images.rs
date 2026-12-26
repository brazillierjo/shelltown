//! Images in the person's lines: an inline image is decoded and typed from its first bytes, never from a name; an image at an
//! address or a path is never fetched nor read. Claude Code's note about an attached image shows its file name, never its path.
use super::{str_field, Aggregator, TranscriptEvent};
use crate::fingerprint::sha256_hex;
use crate::neutralize::neutralize_line;
use crate::protocol::*;
use serde_json::{Map, Value};

impl Aggregator {
    pub(super) fn image_block(&mut self, block: &Map<String, Value>) -> Option<ImageBlock> {
        if !self.cfg.keep_content {
            return None;
        }
        let source = block.get("source").and_then(Value::as_object);
        let blocked = |state, host| ImageBlock {
            kind: LitImage,
            state,
            media: None,
            alt: None,
            remote_host: host,
        };
        let Some(source) = source else {
            return Some(blocked(ImageBlockState::Missing, None));
        };
        match str_field(source, "type").unwrap_or("") {
            "base64" => {
                let Some(bytes) = str_field(source, "data").and_then(decode_base64) else {
                    return Some(blocked(ImageBlockState::RefusedType, None));
                };
                let Some(mime) = sniff_image(&bytes) else {
                    return Some(blocked(ImageBlockState::RefusedType, None));
                };
                let hash = sha256_hex(&bytes);
                let (width, height) =
                    png_size(&bytes).map_or((None, None), |(w, h)| (Some(w), Some(h)));
                let media = MediaRef {
                    id: format!(
                        "med_{}",
                        &sha256_hex(format!("{}|{hash}", self.cfg.provider_session).as_bytes())
                            [..32]
                    ),
                    mime: mime.to_string(),
                    size: bytes.len() as u64,
                    sha256: Some(hash),
                    name: None,
                    width,
                    height,
                    origin: MediaRefOrigin::TranscriptInline,
                    expires_at: None,
                };
                self.batch.events.push(TranscriptEvent::MediaInline {
                    media: media.clone(),
                    bytes,
                });
                Some(ImageBlock {
                    kind: LitImage,
                    state: ImageBlockState::Available,
                    media: Some(media),
                    alt: None,
                    remote_host: None,
                })
            }
            "url" => match str_field(source, "url").and_then(remote_host) {
                Some(host) => Some(blocked(ImageBlockState::BlockedRemote, Some(host))),
                None => Some(blocked(ImageBlockState::BlockedScope, None)),
            },
            // A path read from a transcript never creates a media item: otherwise any file could be read.
            _ => Some(blocked(ImageBlockState::BlockedScope, None)),
        }
    }
}

/// `[Image: source: /abs/path/x.png]` is Claude Code's note to the model about an image the person attached. The client sees the
/// file name, never the path (no absolute path reaches a client).
pub(super) fn mask_image_sources(text: &str) -> String {
    const OPEN: &str = "[Image: source: ";
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(OPEN) {
        let after = &rest[at + OPEN.len()..];
        // The note ends at a `]` that closes the line or is followed by a space: a `]` inside the path does not end it.
        let end = after
            .char_indices()
            .find(|(i, c)| {
                *c == ']'
                    && after[i + 1..]
                        .chars()
                        .next()
                        .is_none_or(char::is_whitespace)
            })
            .map(|(i, _)| i);
        let Some(end) = end else { break };
        out.push_str(&rest[..at]);
        let name = after[..end].rsplit('/').next().unwrap_or("");
        out.push_str("[Image: ");
        out.push_str(name);
        out.push(']');
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    out
}

fn decode_base64(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let mut acc: u32 = 0;
    let mut bits = 0;
    for &c in text.as_bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' | b'\n' | b'\r' => continue,
            _ => return None,
        };
        acc = (acc << 6) | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Some(out)
}

/// The type of an image comes from its first bytes, never from the name or the transcript. No SVG.
pub fn sniff_image(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]) {
        Some("image/png")
    } else if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        Some("image/jpeg")
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some("image/gif")
    } else if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("image/webp")
    } else {
        None
    }
}

fn png_size(bytes: &[u8]) -> Option<(u64, u64)> {
    if bytes.len() < 24 || !bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        return None;
    }
    let width = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
    let height = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
    Some((u64::from(width), u64::from(height)))
}

/// Real host of an `http` or `https` address. Any other scheme: `None`.
fn remote_host(url: &str) -> Option<String> {
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))?;
    let authority = rest.split(['/', '?', '#']).next()?;
    let host = authority.rsplit('@').next()?;
    let host = host.split(':').next()?;
    let clean = neutralize_line(host, 253);
    (!clean.is_empty()).then_some(clean)
}

#[cfg(test)]
mod image_source_tests {
    use super::*;

    #[test]
    fn an_attached_image_shows_its_name_never_its_path() {
        assert_eq!(
            mask_image_sources("[Image: source: /Users/x/Library/Application Support/Shelltown/hosted/ses_1/attachments/ab12.png]"),
            "[Image: ab12.png]"
        );
        assert_eq!(
            mask_image_sources("a [Image: source: /p/one.png] b [Image: source: /q/two.jpg] c"),
            "a [Image: one.png] b [Image: two.jpg] c"
        );
        assert_eq!(mask_image_sources("no image here"), "no image here");
        // A `]` inside the path does not leak a piece of it.
        assert_eq!(
            mask_image_sources("[Image: source: /Users/me/shots [1]/x.png]"),
            "[Image: x.png]"
        );
        // An unterminated note is left as it is rather than cut.
        assert_eq!(
            mask_image_sources("[Image: source: /p/x"),
            "[Image: source: /p/x"
        );
    }
}
