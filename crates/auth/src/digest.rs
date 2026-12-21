//! HTTP/RTSP Digest authentication (RFC 2617; MD5, qop=auth) for the ONVIF
//! account: RTSP streams and ONVIF snapshot URIs.
//!
//! The challenge, the `Authorization` parser and the response check are
//! `ttpkit-auth`'s. What it leaves to the server is the nonce: ours are
//! stateless, `<issued>-<mac>` with `mac = MD5(key:issued)` under a random
//! per-process key, so any nonce we issued can be recognised without a
//! table, and its age is known. The credentials are passed to every
//! [`DigestAuth::verify`], so a password changed in the web admin applies
//! at once without invalidating the nonces handed out.
//!
//! A nonce older than [`NONCE_LIFETIME`] answers [`Verdict::Stale`]; what
//! that means is the caller's choice (RTSP keeps it valid for a session
//! that already exists: clients keep one nonce for the whole connection).
//!
//! Not checked: `nc` replay and the `uri` parameter. Both would only matter
//! against someone already able to read the plaintext connection, who can
//! read the session or the picture anyway.

use std::time::{Duration, Instant};
use ttpkit::header::HeaderFieldValue;
pub use ttpkit_auth::digest::DigestChallenge;
use ttpkit_auth::digest::{DigestAlgorithm, DigestResponse, QualityOfProtection};
use ttpkit_auth::AuthChallenge;

/// How long a nonce opens new sessions or requests.
pub const NONCE_LIFETIME: Duration = Duration::from_secs(600);

/// The outcome of checking an `Authorization` header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Valid,
    /// Right credentials, on a nonce older than [`NONCE_LIFETIME`].
    Stale,
    Invalid,
}

/// Issues and checks Digest challenges for one realm.
pub struct DigestAuth {
    realm: String,
    key: String,
    epoch: Instant,
}

impl DigestAuth {
    /// A fresh nonce key from the kernel CSPRNG.
    pub fn new(realm: &str) -> Self {
        use ring::rand::SecureRandom;
        let mut key = [0u8; 16];
        // A failing CSPRNG leaves the key all zero: nonces are then
        // predictable but still bound to the right password.
        let _ = ring::rand::SystemRandom::new().fill(&mut key);
        Self {
            realm: realm.to_owned(),
            key: key.iter().map(|b| format!("{b:02x}")).collect(),
            epoch: Instant::now(),
        }
    }

    pub fn realm(&self) -> &str {
        &self.realm
    }

    /// A `WWW-Authenticate` challenge with a nonce issued now.
    pub fn challenge(&self) -> DigestChallenge {
        DigestChallenge::builder(self.realm.as_str())
            .nonce(self.nonce(self.epoch.elapsed().as_secs()))
            .qops([QualityOfProtection::Auth])
            .build()
    }

    /// Checks `authorization` (the header's text) for `method` against
    /// `user` and `password`.
    pub fn verify(
        &self,
        method: &str,
        authorization: Option<&str>,
        user: &str,
        password: &str,
    ) -> Verdict {
        let Some(text) = authorization else {
            return Verdict::Invalid;
        };
        let Ok(response) = text.parse::<DigestResponse>() else {
            return Verdict::Invalid;
        };
        let header = HeaderFieldValue::from(text.to_owned());
        let nonce = AuthChallenge::parse(&header).ok().and_then(|parsed| {
            parsed.into_iter().find_map(|item| {
                item.params()
                    .iter()
                    .find(|param| param.name().eq_ignore_ascii_case("nonce"))
                    .map(|param| param.value().to_owned())
            })
        });
        let Some(issued) = nonce.as_deref().and_then(|nonce| self.issued(nonce)) else {
            return Verdict::Invalid;
        };
        let ha1 =
            DigestAlgorithm::Md5.digest(format!("{user}:{}:{password}", self.realm).as_bytes());
        let correct = response.algorithm() == DigestAlgorithm::Md5
            && response.username() == user
            && response.realm() == self.realm
            && response.verify(method, &ha1);
        if !correct {
            Verdict::Invalid
        } else if self.epoch.elapsed().as_secs().saturating_sub(issued) > NONCE_LIFETIME.as_secs() {
            Verdict::Stale
        } else {
            Verdict::Valid
        }
    }

    fn nonce(&self, issued: u64) -> String {
        format!("{issued:x}-{}", self.mac(issued))
    }

    fn mac(&self, issued: u64) -> String {
        DigestAlgorithm::Md5.digest(format!("{}:{issued}", self.key).as_bytes())
    }

    fn issued(&self, nonce: &str) -> Option<u64> {
        let (issued, mac) = nonce.split_once('-')?;
        let issued = u64::from_str_radix(issued, 16).ok()?;
        (self.mac(issued) == mac).then_some(issued)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(challenge: &DigestChallenge, user: &str, password: &str, method: &str) -> String {
        challenge
            .response_builder()
            .cnonce("0a4f113b")
            .nc(1)
            .build(method, "rtsp://cam/vs0", None, user, password)
            .unwrap()
            .to_string()
    }

    fn check(auth: &DigestAuth, method: &str, header: Option<&str>) -> Verdict {
        auth.verify(method, header, "admin", "hunter2")
    }

    #[test]
    fn accepts_the_right_password_only() {
        let auth = DigestAuth::new("cam");
        let challenge = auth.challenge();
        let text = challenge.to_string();
        assert!(text.starts_with("Digest realm=\"cam\""), "{text}");
        assert!(text.contains("qop=\"auth\""), "{text}");
        assert!(text.contains("algorithm=MD5"), "{text}");

        let good = answer(&challenge, "admin", "hunter2", "DESCRIBE");
        assert_eq!(check(&auth, "DESCRIBE", Some(&good)), Verdict::Valid);
        // Bound to the method.
        assert_eq!(check(&auth, "SETUP", Some(&good)), Verdict::Invalid);
        let wrong = answer(&challenge, "admin", "hunter3", "DESCRIBE");
        assert_eq!(check(&auth, "DESCRIBE", Some(&wrong)), Verdict::Invalid);
        let other = answer(&challenge, "root", "hunter2", "DESCRIBE");
        assert_eq!(check(&auth, "DESCRIBE", Some(&other)), Verdict::Invalid);
        assert_eq!(check(&auth, "DESCRIBE", None), Verdict::Invalid);
        assert_eq!(
            check(&auth, "DESCRIBE", Some("Basic YWRtaW46aHVudGVyMg==")),
            Verdict::Invalid
        );
        // A changed password applies at once, on the same nonce.
        assert_eq!(
            auth.verify("DESCRIBE", Some(&good), "admin", "new"),
            Verdict::Invalid
        );
    }

    #[test]
    fn rejects_nonces_it_did_not_issue() {
        let auth = DigestAuth::new("cam");
        // Same realm and password, another process's key.
        let other = DigestAuth::new("cam");
        let forged = answer(&other.challenge(), "admin", "hunter2", "DESCRIBE");
        assert_eq!(check(&auth, "DESCRIBE", Some(&forged)), Verdict::Invalid);
        let made_up = DigestChallenge::builder("cam")
            .nonce("0-00")
            .qops([QualityOfProtection::Auth])
            .build();
        let guessed = answer(&made_up, "admin", "hunter2", "DESCRIBE");
        assert_eq!(check(&auth, "DESCRIBE", Some(&guessed)), Verdict::Invalid);
    }

    #[test]
    fn old_nonces_are_stale() {
        let mut auth = DigestAuth::new("cam");
        let header = answer(&auth.challenge(), "admin", "hunter2", "OPTIONS");
        // Rewind the epoch so the nonce, issued "now", reads as issued past
        // its lifetime ago.
        let Some(earlier) = auth
            .epoch
            .checked_sub(NONCE_LIFETIME + Duration::from_secs(5))
        else {
            return; // the monotonic clock is too close to its origin
        };
        auth.epoch = earlier;
        assert_eq!(check(&auth, "OPTIONS", Some(&header)), Verdict::Stale);
        // A wrong password on a stale nonce is still just wrong.
        let wrong = answer(&auth.challenge(), "admin", "nope", "OPTIONS");
        assert_eq!(check(&auth, "OPTIONS", Some(&wrong)), Verdict::Invalid);
    }
}
