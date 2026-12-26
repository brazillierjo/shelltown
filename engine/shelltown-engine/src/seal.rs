//! The engine's signing key and the seals made with it. The key lives in the keychain (`security`, never on a command line), or in
//! a file in tests; a seal is the MAC of its record under that key, so a line another process writes to the database is no seal.
//! A step back raises the revocation epoch (#84), which voids every seal made before it; the live ones are made again under the
//! new epoch. Each kind of seal owns its record and says which of its seals are still live: a repository's approval
//! (`repo_trust.rs`), a project's `gh` read (`pullrequests.rs`), a default mode (`modes.rs`).
use crate::engine::Engine;
use crate::util::{constant_time_eq, log, now_ms, write_private};
use sha2::{Digest, Sha256};
use shelltown_core::fingerprint::sha256_hex;
use shelltown_core::ids::random_hex;
use std::path::Path;

/// The keychain entry's service. Its name comes from the scheduled tasks it first signed (removed on 13 November 2026); it stays,
/// since every seal in the person's database was made under its key.
const KEY_SERVICE: &str = "app.shelltown.mac.tasks";

/// The key at its epoch, read once and kept; a keychain that refused or stayed silent is asked again five minutes later only.
#[derive(Default)]
pub struct SealState {
    key: Option<SealKey>,
    retry_at: u64,
    /// The key is being read off the engine loop (`seal_key_warm_up`).
    reading: bool,
}

fn hmac_sha256(key: &[u8], message: &[u8]) -> [u8; 32] {
    let mut k = [0u8; 64];
    if key.len() > 64 {
        k[..32].copy_from_slice(&Sha256::digest(key));
    } else {
        k[..key.len()].copy_from_slice(key);
    }
    let mut inner = Sha256::new();
    inner.update(k.map(|b| b ^ 0x36));
    inner.update(message);
    let mut outer = Sha256::new();
    outer.update(k.map(|b| b ^ 0x5c));
    outer.update(inner.finalize());
    outer.finalize().into()
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes
        .iter()
        .fold(String::with_capacity(bytes.len() * 2), |mut out, b| {
            let _ = write!(out, "{b:02x}");
            out
        })
}

/// `security find-generic-password` for one account of the engine's keychain entry.
fn security_find(account: &str) -> Option<crate::spawn::Captured> {
    crate::spawn::run_capture(
        Path::new("/usr/bin/security"),
        &[
            "find-generic-password",
            "-s",
            KEY_SERVICE,
            "-a",
            account,
            "-w",
        ],
        &[("PATH", "/usr/bin:/bin")],
        std::time::Duration::from_secs(15),
        256,
    )
    .ok()
}

/// Signing key: the keychain (`security`), or a file in tests. Created on first need.
fn signing_key(file: Option<&Path>) -> Option<Vec<u8>> {
    if let Some(path) = file {
        if let Ok(text) = std::fs::read_to_string(path) {
            let t = text.trim();
            if t.len() >= 32 {
                return Some(t.as_bytes().to_vec());
            }
        }
        let fresh = random_hex(32);
        write_private(path, fresh.as_bytes()).ok()?;
        return Some(fresh.into_bytes());
    }
    let find = security_find("signature")?;
    if find.status == Some(0) {
        let t = String::from_utf8_lossy(&find.stdout).trim().to_string();
        if t.len() >= 32 {
            return Some(t.into_bytes());
        }
    }
    let fresh = random_hex(32);
    // Final audit, attack 5: the key no longer goes through the arguments (`ps`, `KERN_PROCARGS2` showed it to any process
    // of the same user during the call). `security -i` reads its command on standard input.
    security_store("signature", &fresh).then(|| fresh.into_bytes())
}

/// Where the revocation epoch of one database is kept (#84): its own account of the keychain entry, named after the data folder,
/// since every build shares the signing key but each has its own database; in tests, a file beside the key file.
enum EpochPlace {
    Account(String),
    File(std::path::PathBuf),
}

impl EpochPlace {
    fn of(key_file: Option<&Path>, data_dir: &Path) -> EpochPlace {
        match key_file {
            Some(path) => {
                let mut name = path.as_os_str().to_owned();
                name.push(".epoch");
                EpochPlace::File(name.into())
            }
            None => {
                let folder = sha256_hex(data_dir.as_os_str().as_encoded_bytes());
                EpochPlace::Account(format!("epoch-{}", &folder[..16]))
            }
        }
    }

    /// The epoch, kept where the database cannot roll it back. No entry yet is epoch 0; an entry that cannot be read is nothing
    /// (no seal holds).
    fn read(&self) -> Option<u64> {
        let text = match self {
            EpochPlace::File(path) => match std::fs::read_to_string(path) {
                Ok(text) => text,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Some(0),
                Err(_) => return None,
            },
            EpochPlace::Account(account) => {
                let find = security_find(account)?;
                match find.status {
                    Some(0) => String::from_utf8_lossy(&find.stdout).into_owned(),
                    // errSecItemNotFound: no seal of this database was ever revoked.
                    Some(44) => return Some(0),
                    _ => return None,
                }
            }
        };
        text.trim().parse().ok()
    }

    /// Stores the new epoch: true only once it is in place (the keychain is read back).
    fn store(&self, epoch: u64) -> bool {
        match self {
            EpochPlace::File(path) => std::fs::write(path, epoch.to_string()).is_ok(),
            EpochPlace::Account(account) => security_store(account, &epoch.to_string()),
        }
    }
}

/// Writes one account of the engine's keychain entry through `security -i`, the command arriving on standard input (never on a
/// command line, where any process of the same user would see it), then reads it back: `security -i` returns 0 even if the
/// command fails.
fn security_store(account: &str, value: &str) -> bool {
    if !value.bytes().all(|b| b.is_ascii_hexdigit()) {
        return false; // The command is a line of text: nothing but hexadecimal goes into it.
    }
    let line = format!("add-generic-password -s {KEY_SERVICE} -a {account} -w {value} -U\n");
    let written = crate::spawn::run_capture_stdin(
        Path::new("/usr/bin/security"),
        &["-i"],
        &[("PATH", "/usr/bin:/bin")],
        std::time::Duration::from_secs(15),
        256,
        line.as_bytes(),
    )
    .is_ok_and(|out| out.status == Some(0) && !out.timed_out);
    written
        && security_find(account).is_some_and(|check| {
            check.status == Some(0) && String::from_utf8_lossy(&check.stdout).trim() == value
        })
}

/// The signing key at the revocation epoch (#84). A seal is the MAC of `domain|part|part…` under the key, in hex: one format for
/// every sealed record. Raising the epoch voids every seal made under an older one, so a string the person dropped reads as no
/// seal even when another process writes it back to the database. Epoch 0 is the format from before epochs: those seals hold
/// until the first revocation makes every live one again.
#[derive(Clone)]
pub(crate) struct SealKey {
    pub key: Vec<u8>,
    pub epoch: u64,
}

impl SealKey {
    pub(crate) fn seal(&self, domain: &str, parts: &[&str]) -> String {
        let domain = match self.epoch {
            0 => domain.to_string(),
            n => format!("{domain}#{n}"),
        };
        let message = std::iter::once(domain.as_str())
            .chain(parts.iter().copied())
            .collect::<Vec<_>>()
            .join("|");
        hex(&hmac_sha256(&self.key, message.as_bytes()))
    }

    /// Is `stored` the seal of `domain` and `parts` under this key? Constant-time.
    pub(crate) fn unseal(&self, domain: &str, parts: &[&str], stored: &str) -> bool {
        constant_time_eq(self.seal(domain, parts).as_bytes(), stored.as_bytes())
    }
}

impl Engine {
    /// The signing key at the current revocation epoch. Nothing when either cannot be read: no seal holds and none is made
    /// (cautious). A keychain that refused or stayed silent is not asked again for five minutes: each read can block the engine
    /// loop up to 15 s.
    pub(crate) fn sealing_key(&mut self) -> Option<SealKey> {
        let now = now_ms();
        if self.seals.key.is_none() && now >= self.seals.retry_at {
            self.seals.key = signing_key(self.o.seal_key_file.as_deref()).and_then(|key| {
                Some(SealKey {
                    epoch: self.epoch_place().read()?,
                    key,
                })
            });
            if self.seals.key.is_none() {
                self.seals.retry_at = now + 300_000;
            }
        }
        self.seals.key.clone()
    }

    /// Reads the key from the keychain off the engine loop, once the engine starts, so that the first seal to check finds it
    /// already there instead of waiting up to 15 s for `security` on the loop. Read only: a key is created only on the loop, on
    /// first need (`sealing_key`), so two creations never race. A key the loop read meanwhile is kept.
    pub(crate) fn seal_key_warm_up(&mut self) {
        if self.seals.key.is_some() || self.seals.reading || self.o.seal_key_file.is_some() {
            return;
        }
        let place = self.epoch_place();
        let sent = self.guard.submit(
            "seal:key".into(),
            Path::new("/run/seal-key/x"),
            move || {
                let find = security_find("signature")?;
                let key = String::from_utf8_lossy(&find.stdout).trim().to_string();
                (find.status == Some(0) && key.len() >= 32).then_some(())?;
                Some(SealKey {
                    epoch: place.read()?,
                    key: key.into_bytes(),
                })
            },
            |e: &mut Engine, found| {
                e.seals.reading = false;
                if e.seals.key.is_none() {
                    e.seals.key = found.flatten();
                }
            },
        );
        self.seals.reading = sent == crate::guard::Submit::Accepted;
    }

    fn epoch_place(&self) -> EpochPlace {
        EpochPlace::of(self.o.seal_key_file.as_deref(), &self.o.data_dir)
    }

    /// Drops sealed records. The epoch goes up first, every other live seal being made again under it, then the records are
    /// emptied: a stop between the two leaves them sealed under the old epoch, which reads as no seal.
    pub(crate) fn drop_seals(&mut self, records: &[String]) {
        let sealed = records.iter().any(|r| {
            self.store
                .meta(r)
                .ok()
                .flatten()
                .is_some_and(|v| !v.is_empty())
        });
        if sealed {
            self.revoke_seals(records);
        }
        for record in records {
            if let Err(e) = self.store.set_meta(record, "") {
                log("store.set_meta", &e.to_string());
            }
        }
    }

    /// Writes the seal `make` gives under the current key. A different seal it replaces is dropped first, so the new one is made
    /// under the new epoch. False when no seal can be made: no key, no epoch, or the keychain refusing a new one.
    pub(crate) fn put_seal(&mut self, record: &str, make: impl Fn(&SealKey) -> String) -> bool {
        let Some(key) = self.sealing_key() else {
            return false;
        };
        let before = self.store.meta(record).ok().flatten().unwrap_or_default();
        if !before.is_empty() && before != make(&key) {
            self.drop_seals(&[record.to_string()]);
        }
        let Some(key) = self.sealing_key() else {
            return false;
        };
        match self.store.set_meta(record, &make(&key)) {
            Ok(()) => true,
            Err(e) => {
                log("store.set_meta", &e.to_string());
                false
            }
        }
    }

    /// Raises the revocation epoch and makes every live seal but `skip` again under it. If the keychain refuses the new epoch,
    /// no seal holds for the rest of the run, since the old epoch would still accept the dropped one.
    fn revoke_seals(&mut self, skip: &[String]) {
        let Some(now) = self.sealing_key() else {
            return;
        };
        let next = SealKey {
            key: now.key.clone(),
            epoch: now.epoch + 1,
        };
        let mut live = self.default_seals_again(&now, &next);
        live.extend(self.trust_seals_again(&now, &next));
        live.extend(self.gh_seals_again(&now, &next));
        if !self.epoch_place().store(next.epoch) {
            log("seal.revoke", "the new epoch could not be stored");
            self.seals.key = None;
            self.seals.retry_at = u64::MAX;
            return;
        }
        self.seals.key = Some(next);
        for (record, value) in live.iter().filter(|(r, _)| !skip.contains(r)) {
            if let Err(e) = self.store.set_meta(record, value) {
                log("store.set_meta", &e.to_string());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(epoch: u64) -> SealKey {
        SealKey {
            key: b"0123456789abcdef0123456789abcdef".to_vec(),
            epoch,
        }
    }

    /// Records sealed before epochs existed must still verify at epoch 0: the MAC of `domain|part|part…`, same bytes for the
    /// same inputs. A seal of one domain is not a seal of another.
    #[test]
    fn a_seal_is_the_mac_of_its_domain_and_parts() {
        let key = b"0123456789abcdef0123456789abcdef";
        let sealed = at(0).seal("gh_read", &["prj_A", "/w"]);
        assert_eq!(sealed, hex(&hmac_sha256(key, b"gh_read|prj_A|/w")));
        assert!(at(0).unseal("gh_read", &["prj_A", "/w"], &sealed));
        assert!(!at(0).unseal("repo_trust", &["prj_A", "/w"], &sealed));
        assert!(!at(0).unseal("gh_read", &["prj_B", "/w"], &sealed));
        let other = SealKey {
            key: b"other-key-other-key-other-key-00".to_vec(),
            epoch: 0,
        };
        assert!(!other.unseal("gh_read", &["prj_A", "/w"], &sealed));
    }

    /// A seal holds at its own epoch only (#84): raising the epoch voids the strings made before, and those made after.
    #[test]
    fn a_seal_holds_at_its_epoch_only() {
        let mode = at(1).seal("default_mode", &["claude", "bypassPermissions"]);
        assert!(at(1).unseal("default_mode", &["claude", "bypassPermissions"], &mode));
        for epoch in [0, 2] {
            assert!(!at(epoch).unseal("default_mode", &["claude", "bypassPermissions"], &mode));
        }
    }

    /// The test epoch lives beside the key file: none is 0, garbage is nothing, a stored one reads back. In the keychain, each
    /// data folder has its own.
    #[test]
    fn the_test_epoch_reads_back_and_garbage_is_no_epoch() {
        let dir = std::env::temp_dir().join(format!("st-epoch-{}", random_hex(6)));
        std::fs::create_dir_all(&dir).unwrap();
        let place = EpochPlace::of(Some(&dir.join("key")), &dir);
        assert_eq!(place.read(), Some(0));
        assert!(place.store(7));
        assert_eq!(place.read(), Some(7));
        std::fs::write(dir.join("key.epoch"), "seven").unwrap();
        assert_eq!(place.read(), None);
        let _ = std::fs::remove_dir_all(&dir);
        let account = |d: &str| match EpochPlace::of(None, Path::new(d)) {
            EpochPlace::Account(a) => a,
            EpochPlace::File(_) => unreachable!(),
        };
        assert_ne!(account("/a/Shelltown"), account("/a/Shelltown-test"));
        assert!(account("/a")
            .bytes()
            .all(|b| b == b'-' || b.is_ascii_alphanumeric()));
    }
}
