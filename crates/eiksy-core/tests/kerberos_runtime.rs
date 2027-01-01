//! Exercises the production core against the same real KDC/sshd fixture as the spike.
#![cfg(any(target_os = "linux", windows))]

use base64::{engine::general_purpose::STANDARD, Engine as _};
use eiksy_core::{
    secure_storage::{MasterKeyProvider, SecureStorageError},
    sessions::{SessionProfile, SshAuthenticationMethod},
    sftp::SftpClient,
    ssh_auth::ResolvedSshAuthentication,
    ssh_connection::connect_ssh_profile,
    ssh_shell::{SshShellEvent, SshShellHandle, TerminalSize},
    ssh_transport::{KnownHostsStore, SshTransport, SshTransportError},
    vault::SecureStorageManager,
};
use std::{env, time::Duration};

#[derive(Clone)]
struct NoSecrets;

impl MasterKeyProvider for NoSecrets {
    fn load_key(&self) -> Result<zeroize::Zeroizing<[u8; 32]>, SecureStorageError> {
        panic!("GSSAPI must never access the secret store")
    }

    fn store_key(&self, _: &[u8; 32]) -> Result<(), SecureStorageError> {
        panic!("GSSAPI must never access the secret store")
    }

    fn delete_key(&self) -> Result<(), SecureStorageError> {
        panic!("GSSAPI must never access the secret store")
    }
}

#[test]
#[ignore = "requires the live Kerberos KDC and OpenSSH fixture"]
fn kerberos_core_shell_sftp_and_proxyjump() {
    assert_eq!(env::var("EIKSY_GSSAPI_SSH_E2E").as_deref(), Ok("1"));
    let host = env::var("EIKSY_GSSAPI_SSH_HOST").unwrap();
    let username = env::var("EIKSY_GSSAPI_SSH_USER").unwrap();
    let port = env::var("EIKSY_GSSAPI_SSH_PORT").unwrap().parse().unwrap();
    let expected = env::var("EIKSY_GSSAPI_SSH_HOST_KEY").unwrap();
    let directory = tempfile::tempdir().unwrap();
    let known_hosts_path = directory.path().join("known_hosts");
    let known_hosts = KnownHostsStore::new(&known_hosts_path);
    let duration = Duration::from_secs(15);
    let mut profile = SessionProfile {
        id: "destination".into(),
        protocol_id: "ssh".into(),
        host,
        port,
        username,
        authentication_method: SshAuthenticationMethod::Gssapi,
        ..SessionProfile::default()
    };
    let auth = ResolvedSshAuthentication::Gssapi;
    let observation = match SshTransport::connect(&profile, &auth, &known_hosts, duration, duration)
    {
        Err(SshTransportError::HostKeyTrustRequired(observation)) => observation,
        Err(error) => panic!("unknown host must require approval: {error}"),
        Ok(_) => panic!("unknown host must not be authenticated"),
    };
    let host_entry = if profile.port == 22 {
        profile.host.clone()
    } else {
        format!("[{}]:{}", profile.host, profile.port)
    };
    let expected_key = format!(
        "{host_entry} {}",
        expected
            .split_whitespace()
            .take(2)
            .collect::<Vec<_>>()
            .join(" ")
    );
    known_hosts.trust(observation).unwrap();
    let pinned = std::fs::read_to_string(&known_hosts_path).unwrap();
    assert!(pinned.starts_with(&expected_key));

    // A different pin for the same logical host/port must fail before Kerberos.
    let mut fields = expected.split_whitespace();
    let key_type = fields.next().unwrap();
    let mut different_key = STANDARD.decode(fields.next().unwrap()).unwrap();
    *different_key.last_mut().unwrap() ^= 1;
    let changed_path = directory.path().join("changed_known_hosts");
    std::fs::write(
        &changed_path,
        format!(
            "{host_entry} {key_type} {}\n",
            STANDARD.encode(different_key)
        ),
    )
    .unwrap();
    assert!(matches!(
        SshTransport::connect(
            &profile,
            &auth,
            &KnownHostsStore::new(changed_path),
            duration,
            duration,
        ),
        Err(SshTransportError::HostKeyChanged { .. })
    ));

    let connection =
        SshTransport::connect(&profile, &auth, &known_hosts, duration, duration).unwrap();
    let shell = SshShellHandle::start(
        connection,
        TerminalSize {
            columns: 80,
            rows: 24,
        },
    )
    .unwrap();
    assert_eq!(
        shell.events().recv_timeout(duration).unwrap(),
        SshShellEvent::Started
    );
    shell
        .resize(TerminalSize {
            columns: 100,
            rows: 30,
        })
        .unwrap();
    shell
        .send_input(b"printf 'EIKSY_%s\\n' KERBEROS_OK; exit 0\n")
        .unwrap();
    let mut output = Vec::new();
    loop {
        match shell.events().recv_timeout(duration).unwrap() {
            SshShellEvent::Output(chunk) => output.extend(chunk),
            SshShellEvent::Exited { status } => {
                assert_eq!(status, Some(0));
                break;
            }
            event => panic!("unexpected shell event: {event:?}"),
        }
    }
    assert!(String::from_utf8_lossy(&output).contains("EIKSY_KERBEROS_OK"));
    shell.close().unwrap();

    let mut bastion = profile.clone();
    bastion.id = "bastion".into();
    profile
        .options
        .insert("ssh.proxy_jump".into(), bastion.id.clone());
    let storage = SecureStorageManager::new(directory.path(), NoSecrets);
    let connection = connect_ssh_profile(
        &profile,
        &[bastion, profile.clone()],
        &storage,
        &known_hosts,
        duration,
        duration,
    )
    .unwrap();
    let client = SftpClient::open(&connection).unwrap();
    let root = env::var("EIKSY_GSSAPI_SSH_REMOTE_DIR")
        .unwrap_or_else(|_| directory.path().to_str().unwrap().to_owned());
    let remote_dir = format!("{root}/eiksy-runtime-{}", std::process::id());
    let remote_path = format!("{remote_dir}/sftp-test");
    let renamed = format!("{remote_dir}/renamed");
    client.create_directory(&remote_dir).unwrap();
    client.write_file(&remote_path, b"Kerberos SFTP").unwrap();
    assert_eq!(client.read_file(&remote_path).unwrap(), b"Kerberos SFTP");
    assert!(client
        .list_directory_entries(&remote_dir)
        .unwrap()
        .iter()
        .any(|entry| entry.name == "sftp-test"));
    let draft = format!("{remote_dir}/draft.txt");
    client.save_checked(&draft, b"v1", None).unwrap();
    assert!(client.save_checked(&draft, b"overwrite", None).is_err());
    assert_eq!(client.editor_text(&draft).unwrap(), "v1");
    client.save_checked(&draft, b"v2", Some("v1")).unwrap();
    assert!(client.save_checked(&draft, b"stale", Some("v1")).is_err());
    assert_eq!(client.editor_text(&draft).unwrap(), "v2");
    client.remove_file(&draft).unwrap();
    client.rename(&remote_path, &renamed).unwrap();
    client.remove_file(&renamed).unwrap();
    client.remove_directory(&remote_dir).unwrap();
}
