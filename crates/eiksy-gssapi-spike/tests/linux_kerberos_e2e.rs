//! Live Linux Kerberos context exchange against the system acceptor credentials.
//!
//! Run with a valid client TGT and a service keytab:
//! EIKSY_GSSAPI_E2E=1 EIKSY_GSSAPI_HOST=ssh.example.test \
//! KRB5_KTNAME=FILE:/path/to/host.keytab \
//! cargo test -p eiksy-gssapi-spike --test linux_kerberos_e2e -- --ignored
//!
//! This validates the native provider and MIC exchange independently of SSH
//! transport framing. The SSH protocol integration remains a separate gate.

#![cfg(target_os = "linux")]

use eiksy_gssapi_spike::{LinuxGssapiProvider, PlatformGssapiProvider};
use libgssapi::{
    context::{SecurityContext, ServerCtx},
    credential::{Cred, CredUsage},
    name::Name,
    oid::{OidSet, GSS_MECH_KRB5, GSS_NT_HOSTBASED_SERVICE},
};
use russh::GssapiStep;

#[tokio::test]
#[ignore = "requires a live Kerberos KDC, client TGT, and service keytab"]
async fn exchanges_kerberos_context_and_verifies_client_mic() {
    if std::env::var("EIKSY_GSSAPI_E2E").as_deref() != Ok("1") {
        panic!("set EIKSY_GSSAPI_E2E=1 to run the live Kerberos test");
    }

    let host = std::env::var("EIKSY_GSSAPI_HOST")
        .expect("EIKSY_GSSAPI_HOST must be the canonical service hostname");
    assert!(
        std::env::var_os("KRB5_KTNAME").is_some(),
        "KRB5_KTNAME must point to a keytab containing host/{host}"
    );

    let service = format!("host@{host}");
    let service_name = Name::new(service.as_bytes(), Some(GSS_NT_HOSTBASED_SERVICE)).unwrap();
    let canonical_name = service_name.canonicalize(Some(GSS_MECH_KRB5)).unwrap();
    let mechanisms = OidSet::singleton(GSS_MECH_KRB5).unwrap();
    let acceptor_credential = Cred::acquire(
        Some(&canonical_name),
        None,
        CredUsage::Accept,
        Some(&mechanisms),
    )
    .expect("service keytab must provide acceptor credentials");
    let mut acceptor = ServerCtx::new(Some(acceptor_credential));

    let mut initiator = LinuxGssapiProvider::new(&host).unwrap();
    let first = initiator
        .step(
            Some(LinuxGssapiProvider::offered_mechanisms().remove(0)),
            None,
            Vec::new(),
        )
        .await
        .expect("initiator must create its initial Kerberos token");

    let first_token = match first {
        GssapiStep::Continue { token } => token,
        GssapiStep::Complete { .. } => panic!("initiator completed before the acceptor step"),
    };
    let server_token = acceptor
        .step(&first_token, None)
        .expect("acceptor must process the initial token")
        .expect("mutual authentication must produce a server token");

    let mic_data = b"eiksy-rfc4462-mech-list-mic";
    let final_step = initiator
        .step(None, Some(server_token.to_vec()), mic_data.to_vec())
        .await
        .expect("initiator must complete the mutual-authentication step");

    let (final_token, mic) = match final_step {
        GssapiStep::Complete { token, mic } => (token, mic),
        GssapiStep::Continue { .. } => panic!("initiator did not complete the GSSAPI context"),
    };

    if let Some(token) = final_token {
        let extra = acceptor
            .step(&token, None)
            .expect("acceptor must process the final initiator token");
        assert!(
            extra.is_none(),
            "acceptor unexpectedly requested another token"
        );
    }

    let mic = mic.expect("completed integrity-protected context must produce a MIC");
    acceptor
        .verify_mic(mic_data, &mic)
        .expect("acceptor must verify the initiator MIC");
}
