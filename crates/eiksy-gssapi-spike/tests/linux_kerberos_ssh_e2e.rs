//! Full RFC 4462 authentication against a real OpenSSH server.
//!
//! Requires a Kerberos TGT in the process default credential cache and an
//! OpenSSH server configured with GSSAPIAuthentication yes.
//!
//! EIKSY_GSSAPI_SSH_E2E=1
//! EIKSY_GSSAPI_SSH_HOST=ssh.example.test
//! EIKSY_GSSAPI_SSH_USER=alice
//! EIKSY_GSSAPI_SSH_HOST_KEY="ssh-ed25519 AAAA..."
//! cargo test -p eiksy-gssapi-spike --test linux_kerberos_ssh_e2e -- --ignored

#![cfg(target_os = "linux")]

use std::{env, sync::Arc, time::Duration};

use eiksy_gssapi_spike::{LinuxGssapiProvider, RusshGssapiAuthenticator};
use russh::{
    client::{self, AuthResult, Handler},
    keys::PublicKeyOrCertificate,
};

struct PinnedHostKey {
    expected: String,
}

impl Handler for PinnedHostKey {
    type Error = russh::Error;

    async fn check_server_key(
        &mut self,
        server_public_key: &PublicKeyOrCertificate,
    ) -> Result<bool, Self::Error> {
        // OpenSSH .pub files commonly include a trailing human-readable
        // comment, while russh serializes the same key without that comment.
        // Compare the key type and base64 payload, never the optional comment.
        let presented = server_public_key.public_key().to_openssh().ok();
        let key_identity = |value: &str| {
            let mut fields = value.split_whitespace();
            match (fields.next(), fields.next()) {
                (Some(key_type), Some(key_data)) => Some((key_type, key_data)),
                _ => None,
            }
        };
        Ok(presented
            .as_deref()
            .and_then(key_identity)
            == key_identity(&self.expected))
    }
}

#[tokio::test]
#[ignore = "requires a live Kerberos KDC, TGT, and OpenSSH GSSAPI server"]
async fn authenticates_to_openssh_using_rfc4462_gssapi_with_mic() {
    assert_eq!(
        env::var("EIKSY_GSSAPI_SSH_E2E").as_deref(),
        Ok("1"),
        "set EIKSY_GSSAPI_SSH_E2E=1 to run the live SSH test"
    );

    let host = env::var("EIKSY_GSSAPI_SSH_HOST")
        .expect("EIKSY_GSSAPI_SSH_HOST must be the canonical host principal name");
    let user = env::var("EIKSY_GSSAPI_SSH_USER")
        .expect("EIKSY_GSSAPI_SSH_USER must be the local SSH account name");
    let expected_host_key = env::var("EIKSY_GSSAPI_SSH_HOST_KEY")
        .expect("EIKSY_GSSAPI_SSH_HOST_KEY must contain the pinned OpenSSH public host key");
    let port = env::var("EIKSY_GSSAPI_SSH_PORT")
        .unwrap_or_else(|_| "22".to_owned())
        .parse::<u16>()
        .expect("EIKSY_GSSAPI_SSH_PORT must be a valid TCP port");

    assert!(!host.trim().is_empty(), "SSH host must not be empty");
    assert!(!user.trim().is_empty(), "SSH user must not be empty");
    assert!(
        !expected_host_key.trim().is_empty(),
        "SSH host key pin must not be empty"
    );

    let config = client::Config {
        inactivity_timeout: Some(Duration::from_secs(20)),
        ..Default::default()
    };
    let mut session = client::connect(
        Arc::new(config),
        (host.as_str(), port),
        PinnedHostKey {
            expected: expected_host_key,
        },
    )
    .await
    .expect("SSH handshake and pinned host-key verification must succeed");

    let provider = LinuxGssapiProvider::new(&host).expect("valid Kerberos service hostname");
    let mechanisms = LinuxGssapiProvider::offered_mechanisms();
    let mut authenticator =
        RusshGssapiAuthenticator::new(provider, mechanisms.clone()).expect("Kerberos mechanism");

    let result: AuthResult = session
        .authenticate_gssapi_with_mic(user, mechanisms, &mut authenticator)
        .await
        .expect("RFC 4462 GSSAPI exchange with OpenSSH must complete");

    assert!(
        result.success(),
        "OpenSSH rejected GSSAPI authentication; check principal mapping and sshd policy"
    );
}
