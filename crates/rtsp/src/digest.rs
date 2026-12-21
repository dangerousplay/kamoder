//! RTSP Digest authentication for the ONVIF account: the shared engine in
//! [`auth::digest`] with this server's fixed credentials and RTSP header
//! type. See there for the nonce scheme and what is not checked.

use msf_rtsp::header::HeaderFieldValue;

pub use auth::digest::{Verdict, NONCE_LIFETIME};

/// The realm's challenges plus the one account RTSP accepts.
pub struct DigestAuth {
    inner: auth::digest::DigestAuth,
    user: String,
    password: String,
}

impl DigestAuth {
    pub fn new(realm: &str, user: &str, password: &str) -> Self {
        Self {
            inner: auth::digest::DigestAuth::new(realm),
            user: user.to_owned(),
            password: password.to_owned(),
        }
    }

    pub fn challenge(&self) -> auth::digest::DigestChallenge {
        self.inner.challenge()
    }

    pub fn verify(&self, method: &str, authorization: Option<&HeaderFieldValue>) -> Verdict {
        let text = authorization.and_then(|h| h.to_str().ok());
        self.inner.verify(method, text, &self.user, &self.password)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checks_the_configured_account() {
        let auth = DigestAuth::new("cam", "admin", "hunter2");
        let challenge = auth.challenge();
        let header = |user: &str, password: &str| {
            HeaderFieldValue::from(
                challenge
                    .response_builder()
                    .cnonce("0a4f113b")
                    .nc(1)
                    .build("DESCRIBE", "rtsp://cam/vs0", None, user, password)
                    .unwrap()
                    .to_string(),
            )
        };
        assert_eq!(
            auth.verify("DESCRIBE", Some(&header("admin", "hunter2"))),
            Verdict::Valid
        );
        assert_eq!(
            auth.verify("DESCRIBE", Some(&header("admin", "x"))),
            Verdict::Invalid
        );
        assert_eq!(auth.verify("DESCRIBE", None), Verdict::Invalid);
    }
}
