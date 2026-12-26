//! A repository's approval: the person read what its configuration would run (`repo_scan.rs`) and approved it on the notch.
//! The approval is a seal (`seal.rs`) in the database's `meta`, `repo_trust:<project>`, holding the configuration's
//! fingerprint: a changed configuration, or a line another process writes, is no approval (final audit, attack 3).
use crate::engine::Engine;
use crate::seal::SealKey;

const DOMAIN: &str = "repo_trust";

/// The record of a repository's approval, in the database's `meta`.
pub(crate) fn trust_record(project_id: &str) -> String {
    format!("repo_trust:{project_id}")
}

/// A repository's approval: `fingerprint.mac`, the mac binding the approval to the project and to the fingerprint.
pub(crate) fn trust_seal(key: &SealKey, project_id: &str, fingerprint: &str) -> String {
    format!(
        "{fingerprint}.{}",
        key.seal(DOMAIN, &[project_id, fingerprint])
    )
}

/// The approved fingerprint, if the seal is authentic for this project. Nothing without a key, nothing for an old format.
pub(crate) fn trust_unseal(
    key: Option<&SealKey>,
    project_id: &str,
    stored: &str,
) -> Option<String> {
    let (fingerprint, mac) = stored.split_once('.')?;
    key?.unseal(DOMAIN, &[project_id, fingerprint], mac)
        .then(|| fingerprint.to_string())
}

impl Engine {
    /// The approvals still live under `now`, made again under `next` (#84).
    pub(crate) fn trust_seals_again(&self, now: &SealKey, next: &SealKey) -> Vec<(String, String)> {
        self.projects
            .keys()
            .filter_map(|id| {
                let record = trust_record(id);
                let stored = self.store.meta(&record).ok().flatten()?;
                let fingerprint = trust_unseal(Some(now), id, &stored)?;
                Some((record, trust_seal(next, id, &fingerprint)))
            })
            .collect()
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

    #[test]
    fn an_approval_is_bound_to_project_fingerprint_and_key() {
        let key = &at(0);
        let sealed = trust_seal(key, "prj_A", "aabbcc");
        assert_eq!(
            trust_unseal(Some(key), "prj_A", &sealed).as_deref(),
            Some("aabbcc")
        );
        // A line written by another process: bare fingerprint, made-up seal, other project, other key, no key.
        assert_eq!(trust_unseal(Some(key), "prj_A", "aabbcc"), None);
        assert_eq!(trust_unseal(Some(key), "prj_A", "aabbcc.00"), None);
        assert_eq!(trust_unseal(Some(key), "prj_B", &sealed), None);
        let other = SealKey {
            key: b"other-key-other-key-other-key-00".to_vec(),
            epoch: 0,
        };
        assert_eq!(trust_unseal(Some(&other), "prj_A", &sealed), None);
        assert_eq!(trust_unseal(None, "prj_A", &sealed), None);
        let forged = sealed.replacen("aabbcc", "ddeeff", 1);
        assert_eq!(trust_unseal(Some(key), "prj_A", &forged), None);
    }

    /// Approvals written before epochs existed still verify at epoch 0, and an approval holds at its own epoch only.
    #[test]
    fn an_approval_keeps_its_format_and_its_epoch() {
        let old = format!("aabbcc.{}", at(0).seal(DOMAIN, &["prj_A", "aabbcc"]));
        assert_eq!(trust_seal(&at(0), "prj_A", "aabbcc"), old);
        let sealed = trust_seal(&at(3), "prj_A", "aabbcc");
        assert_eq!(
            trust_unseal(Some(&at(3)), "prj_A", &sealed).as_deref(),
            Some("aabbcc")
        );
        for epoch in [0, 2, 4] {
            assert_eq!(trust_unseal(Some(&at(epoch)), "prj_A", &sealed), None);
        }
    }
}
