#!/usr/bin/env bash
set -euo pipefail

if [[ "$(id -u)" -eq 0 ]]; then
  echo "Run this script as the unprivileged CI user; sudo is used only to start sshd." >&2
  exit 1
fi

for command in kdb5_util kadmin.local krb5kdc kinit kdestroy sshd ssh-keygen cargo; do
  command -v "$command" >/dev/null || {
    echo "Missing required command: $command" >&2
    exit 1
  }
done

REALM="EIKSY.TEST"
CLIENT="runner"
CLIENT_PASSWORD="ci-only-client-password"
TMP_ROOT="$(mktemp -d)"
KRB5_CONFIG_FILE="$TMP_ROOT/krb5.conf"
KDC_CONFIG_FILE="$TMP_ROOT/kdc.conf"
KDC_DATABASE="$TMP_ROOT/principal"
SERVICE_KEYTAB="$TMP_ROOT/ssh.keytab"
SSHD_CONFIG="$TMP_ROOT/sshd_config"
SSHD_PID=""

cleanup() {
  if [[ -n "$SSHD_PID" ]]; then
    sudo kill "$SSHD_PID" >/dev/null 2>&1 || true
  fi
  if [[ -n "${KDC_PID:-}" ]]; then
    kill "$KDC_PID" >/dev/null 2>&1 || true
    wait "$KDC_PID" >/dev/null 2>&1 || true
  fi
  kdestroy >/dev/null 2>&1 || true
  rm -rf "$TMP_ROOT"
}
trap cleanup EXIT

cat >"$KRB5_CONFIG_FILE" <<EOF
[libdefaults]
 default_realm = $REALM
 dns_lookup_kdc = false
 dns_lookup_realm = false
 rdns = false
 dns_canonicalize_hostname = false
 forwardable = true
 ticket_lifetime = 10h

[realms]
 $REALM = {
  kdc = 127.0.0.1:10088
  admin_server = 127.0.0.1:749
 }

[domain_realm]
 .eiksy.test = $REALM
 eiksy.test = $REALM
EOF

cat >"$KDC_CONFIG_FILE" <<EOF
[kdcdefaults]
 kdc_ports = 10088
 kdc_tcp_ports = 10088

[realms]
 $REALM = {
  database_name = $KDC_DATABASE
  key_stash_file = $TMP_ROOT/.k5.EIKSY.TEST
  acl_file = $TMP_ROOT/kadm5.acl
  max_life = 10h
  max_renewable_life = 7d
  default_principal_flags = +preauth
 }
EOF

echo "*/admin@$REALM *" >"$TMP_ROOT/kadm5.acl"
export KRB5_CONFIG="$KRB5_CONFIG_FILE"
export KRB5_KDC_PROFILE="$KDC_CONFIG_FILE"

kdb5_util create -s -P "ci-only-master-password" -r "$REALM"
kadmin.local -r "$REALM" -q "addprinc -pw $CLIENT_PASSWORD $CLIENT@$REALM"
# GitHub-hosted runner accounts are password-locked by default; unlock the
# account for GSSAPI auth. PasswordAuthentication remains disabled in sshd.
sudo passwd -d "$CLIENT" >/dev/null
SERVICE_HOSTNAME="sshd.eiksy.test"
# Use a deterministic service principal independent of runner DNS aliases.
# Resolve it to the loopback SSH endpoint.
echo "127.0.0.1 $SERVICE_HOSTNAME" | sudo tee -a /etc/hosts >/dev/null
kadmin.local -r "$REALM" -q "addprinc -randkey host/$SERVICE_HOSTNAME@$REALM"
kadmin.local -r "$REALM" -q "ktadd -k $SERVICE_KEYTAB host/$SERVICE_HOSTNAME@$REALM"
chmod 600 "$SERVICE_KEYTAB"

krb5kdc -n >"$TMP_ROOT/kdc.log" 2>&1 &
KDC_PID=$!

for attempt in $(seq 1 30); do
  if printf '%s\n' "$CLIENT_PASSWORD" | kinit "$CLIENT@$REALM" >/dev/null 2>&1; then
    break
  fi
  if [[ "$attempt" -eq 30 ]]; then
    cat "$TMP_ROOT/kdc.log" >&2 || true
    echo "Local Kerberos KDC did not become ready" >&2
    exit 1
  fi
  sleep 1
done
klist

# Verify the native context exchange separately from SSH framing.
EIKSY_GSSAPI_E2E=1 EIKSY_GSSAPI_HOST="$SERVICE_HOSTNAME" \
KRB5_KTNAME="FILE:$SERVICE_KEYTAB" \
cargo test -p eiksy-gssapi-spike --test linux_kerberos_e2e -- --ignored --nocapture

sudo ssh-keygen -A
HOST_KEY_PUBLIC="$(sudo cat /etc/ssh/ssh_host_ed25519_key.pub)"
cat >"$SSHD_CONFIG" <<EOF
Port 2222
ListenAddress 127.0.0.1
HostKey /etc/ssh/ssh_host_ed25519_key
PidFile $TMP_ROOT/sshd.pid
UsePAM no
StrictModes no
PasswordAuthentication no
KbdInteractiveAuthentication no
PubkeyAuthentication no
GSSAPIAuthentication yes
# This isolated fixture has a single dedicated service key in its keytab.
# Do not derive an acceptor SPN from the CI runner hostname or reverse DNS.
GSSAPIStrictAcceptorCheck no
GSSAPICleanupCredentials no
Subsystem sftp internal-sftp
AllowTcpForwarding yes
PermitRootLogin no
AllowUsers $CLIENT
LogLevel DEBUG3
EOF

# The live test deliberately aborts two unauthenticated connections to check
# host-key rejection. Disable per-source penalties only on the isolated test
# server, and only on OpenSSH versions that expose this option.
if sudo /usr/sbin/sshd -T -f "$SSHD_CONFIG" | grep -qi '^persourcepenalties '; then
  echo "PerSourcePenalties no" >>"$SSHD_CONFIG"
fi
sudo /usr/sbin/sshd -t -f "$SSHD_CONFIG"
sudo env KRB5_CONFIG="$KRB5_CONFIG_FILE" KRB5_KTNAME="FILE:$SERVICE_KEYTAB" \
  /usr/sbin/sshd -D -e -f "$SSHD_CONFIG" >"$TMP_ROOT/sshd.log" 2>&1 &
SSHD_PID=$!

for attempt in $(seq 1 30); do
  if bash -c '</dev/tcp/127.0.0.1/2222' >/dev/null 2>&1; then
    break
  fi
  if [[ "$attempt" -eq 30 ]]; then
    cat "$TMP_ROOT/sshd.log" >&2 || true
    echo "OpenSSH did not become ready" >&2
    exit 1
  fi
  sleep 1
done

set +e
EIKSY_GSSAPI_SSH_E2E=1 \
EIKSY_GSSAPI_SSH_HOST="$SERVICE_HOSTNAME" \
EIKSY_GSSAPI_SSH_USER="$CLIENT" \
EIKSY_GSSAPI_SSH_HOST_KEY="$HOST_KEY_PUBLIC" \
EIKSY_GSSAPI_SSH_PORT=2222 \
cargo test -p eiksy-gssapi-spike --test linux_kerberos_ssh_e2e -- --ignored --nocapture
TEST_STATUS=$?
if [[ "$TEST_STATUS" -eq 0 ]]; then
  EIKSY_GSSAPI_SSH_E2E=1 \
  EIKSY_GSSAPI_SSH_HOST="$SERVICE_HOSTNAME" \
  EIKSY_GSSAPI_SSH_USER="$CLIENT" \
  EIKSY_GSSAPI_SSH_HOST_KEY="$HOST_KEY_PUBLIC" \
  EIKSY_GSSAPI_SSH_PORT=2222 \
  cargo test -p eiksy-core --test kerberos_runtime -- --ignored --nocapture
  TEST_STATUS=$?
fi
set -e

echo "OpenSSH debug log:" >&2
cat "$TMP_ROOT/sshd.log" >&2 || true
echo "Kerberos KDC log:" >&2
cat "$TMP_ROOT/kdc.log" >&2 || true
exit "$TEST_STATUS"
