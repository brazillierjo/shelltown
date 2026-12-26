//! Media: attachments uploaded and read back in chunks. A type comes from the content, never from a name or a
//! declaration, and a file name read from the database never leaves its folder.
use super::{bad_request, from_store, not_found, ReqError, Res, Upload};
use crate::conn::ConnId;
use crate::engine::{Engine, ALLOWED_MIMES, MEDIA_CHUNK, MEDIA_MAX};
use crate::util::{base64_decode, base64_encode, now_ms};
use shelltown_core::fingerprint::sha256_hex;
use shelltown_core::ids::random_hex;
use shelltown_core::neutralize::{mask_secrets, neutralize_line};
use shelltown_core::protocol::*;
use shelltown_core::safeio::read_regular;
use shelltown_core::transcript::sniff_image;

impl Engine {
    pub(super) fn h_media_get(&mut self, _conn: ConnId, p: MediaGetParams) -> Res<MediaGetResult> {
        // Images and files of the demo conversations: drawn by the code, never read from disk.
        if let Some((media, bytes)) = crate::demo::demo_media(&p.media_id) {
            let offset = p.offset.unwrap_or(0);
            let length = p.length.unwrap_or(MEDIA_CHUNK).clamp(1, MEDIA_CHUNK) as usize;
            let data = chunk_at(&bytes, offset, length).ok_or_else(bad_request)?;
            return Ok(MediaGetResult {
                media,
                offset,
                eof: offset as usize + data.len() == bytes.len(),
                data: base64_encode(data),
            });
        }
        let Some(row) = self.store.media_get(&p.media_id).map_err(from_store)? else {
            return Err(not_found());
        };
        if row.media.expires_at.is_some_and(|at| at < now_ms()) {
            return Err(ReqError::new(ErrorCode::MediaExpired));
        }
        let bytes = match (row.bytes, &row.file) {
            (Some(bytes), _) => bytes,
            (None, Some(file)) => {
                if !plain_file_name(file) {
                    return Err(ReqError::new(ErrorCode::MediaRefused));
                }
                // The path is rebuilt from the root and the UUID: never the one a line may have given (F24).
                let uuid = self
                    .sessions
                    .get(&row.session_id)
                    .and_then(|e| e.provider_id.clone())
                    .or_else(|| {
                        self.store
                            .session(&row.session_id)
                            .ok()
                            .flatten()
                            .and_then(|r| r.provider_id)
                    })
                    .ok_or_else(not_found)?;
                let dir = self
                    .session_dir(&row.session_id, &uuid)
                    .ok_or_else(|| ReqError::new(ErrorCode::MediaExpired))?;
                read_regular(&dir.join("tool-results").join(file), MEDIA_MAX)
                    .map_err(|_| ReqError::new(ErrorCode::MediaExpired))?
            }
            _ => return Err(ReqError::new(ErrorCode::MediaExpired)),
        };
        let bytes = if row.media.mime == "text/plain" {
            mask_secrets(&String::from_utf8_lossy(&bytes))
                .text
                .into_bytes()
        } else {
            bytes
        };
        let offset = p.offset.unwrap_or(0);
        let length = p.length.unwrap_or(MEDIA_CHUNK).clamp(1, MEDIA_CHUNK) as usize;
        let data = chunk_at(&bytes, offset, length).ok_or_else(bad_request)?;
        Ok(MediaGetResult {
            media: row.media,
            offset,
            eof: offset as usize + data.len() == bytes.len(),
            data: base64_encode(data),
        })
    }

    pub(super) fn h_media_put(&mut self, _conn: ConnId, p: MediaPutParams) -> Res<MediaPutResult> {
        const MAX_UPLOADS: usize = 8;
        if p.size > MEDIA_MAX {
            return Err(ReqError::new(ErrorCode::TooLarge));
        }
        if !ALLOWED_MIMES.contains(&p.mime.as_str()) {
            return Err(ReqError::new(ErrorCode::MediaRefused));
        }
        let chunk = base64_decode(&p.data).ok_or_else(bad_request)?;
        let upload_id = match p.upload_id {
            Some(id) => id,
            None => {
                while self.uploads.len() >= MAX_UPLOADS {
                    let oldest = self
                        .uploads
                        .iter()
                        .min_by_key(|(_, u)| u.started_at)
                        .map(|(k, _)| k.clone());
                    match oldest {
                        Some(key) => self.uploads.remove(&key),
                        None => break,
                    };
                }
                let id = format!("upl_{}", random_hex(12));
                let base = p.name.rsplit(['/', '\\']).next().unwrap_or("");
                self.uploads.insert(
                    id.clone(),
                    Upload {
                        name: neutralize_line(base, 160),
                        mime: p.mime.clone(),
                        size: p.size,
                        bytes: Vec::new(),
                        started_at: now_ms(),
                    },
                );
                id
            }
        };
        let Some(upload) = self.uploads.get_mut(&upload_id) else {
            return Err(not_found());
        };
        if p.offset != upload.bytes.len() as u64 {
            return Err(ReqError::new(ErrorCode::Conflict));
        }
        if upload.bytes.len() as u64 + chunk.len() as u64 > upload.size {
            self.uploads.remove(&upload_id);
            return Err(ReqError::new(ErrorCode::TooLarge));
        }
        upload.bytes.extend_from_slice(&chunk);
        let received = upload.bytes.len() as u64;
        if !p.final_ {
            return Ok(MediaPutResult {
                upload_id,
                received,
                media: None,
            });
        }
        let Some(upload) = self.uploads.remove(&upload_id) else {
            return Err(not_found());
        };
        if received != upload.size {
            return Err(bad_request());
        }
        let Some(mime) = content_mime(&upload.bytes, &upload.mime) else {
            return Err(ReqError::new(ErrorCode::MediaRefused));
        };
        let hash = sha256_hex(&upload.bytes);
        if p.sha256
            .as_ref()
            .is_some_and(|wanted| !wanted.eq_ignore_ascii_case(&hash))
        {
            return Err(ReqError::new(ErrorCode::MediaRefused));
        }
        let media = MediaRef {
            id: format!("med_{}", random_hex(16)),
            mime: mime.to_string(),
            size: received,
            sha256: Some(hash),
            name: (!upload.name.is_empty()).then_some(upload.name),
            width: None,
            height: None,
            origin: MediaRefOrigin::Attachment,
            expires_at: None,
        };
        self.store
            .media_put(&media, "", Some(&upload.bytes), None)
            .map_err(from_store)?;
        Ok(MediaPutResult {
            upload_id,
            received,
            media: Some(media),
        })
    }
}

/// Type imposed after checking the content, never taken from the name or the declaration. No SVG: it is code.
fn content_mime(bytes: &[u8], declared: &str) -> Option<&'static str> {
    if let Some(image) = sniff_image(bytes) {
        return Some(image);
    }
    if bytes.starts_with(b"%PDF-") {
        return Some("application/pdf");
    }
    if declared == "text/plain" && !bytes.contains(&0) && std::str::from_utf8(bytes).is_ok() {
        return Some("text/plain");
    }
    None
}

/// A file name read from the database: a single component, with no escape.
fn plain_file_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 255
        && name != "."
        && name != ".."
        && !name.contains('/')
        && !name.contains('\\')
        && !name.contains('\0')
}

/// The bytes from `offset`, at most `length`: `None` past the end (an offset at the end is an empty last chunk).
pub(crate) fn chunk_at(bytes: &[u8], offset: u64, length: usize) -> Option<&[u8]> {
    let rest = bytes.get(usize::try_from(offset).ok()?..)?;
    Some(&rest[..length.min(rest.len())])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn content_decides_the_type_never_the_declaration() {
        assert_eq!(
            content_mime(
                &[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0],
                "text/plain"
            ),
            Some("image/png")
        );
        assert_eq!(
            content_mime(b"%PDF-1.7 x", "image/png"),
            Some("application/pdf")
        );
        assert_eq!(content_mime(b"bonjour", "text/plain"), Some("text/plain"));
        assert_eq!(content_mime(b"bonjour", "image/png"), None);
        assert_eq!(content_mime(b"<svg onload=alert(1)>", "image/png"), None);
        assert_eq!(content_mime(b"a\0b", "text/plain"), None);
        assert_eq!(content_mime(&[0xff, 0xfe, 0x00], "text/plain"), None);
    }

    #[test]
    fn file_name_from_the_base_cannot_escape() {
        for bad in ["", ".", "..", "../x", "a/b", "a\\b", "a\0b"] {
            assert!(!plain_file_name(bad), "{bad:?}");
        }
        assert!(plain_file_name("toolu_01.txt"));
    }
}
