#!/usr/bin/env bash
# Runs the API, web app and a throwaway Keycloak on this machine over HTTPS.
set -euo pipefail
cd "$(dirname "$0")/.."
root=$PWD
engine=${ENGINE:-podman}
keycloak_image=quay.io/keycloak/keycloak:26.6.4
keycloak_name=split-brain-dev-keycloak
tls=$root/.dev/tls

mkdir -p .dev
chmod 700 .dev
openssl x509 -checkend 86400 -noout -in "$tls/tls.crt" >/dev/null 2>&1 || scripts/dev-cert.sh "$tls"
if [[ ! -f .dev/keycloak.env ]]; then
    (umask 077 && printf 'KC_BOOTSTRAP_ADMIN_USERNAME=admin\nKC_BOOTSTRAP_ADMIN_PASSWORD=%s\n' \
        "$(openssl rand -hex 16)" >.dev/keycloak.env)
fi

(cd api && cargo build --locked)
[[ -x web/node_modules/.bin/vite ]] || (cd web && npm ci --no-audit --no-fund)

pids=()
keycloak_started=
cleanup() {
    trap - EXIT INT TERM
    if [[ ${#pids[@]} -gt 0 ]]; then kill "${pids[@]}" 2>/dev/null || true; fi
    if [[ -n $keycloak_started ]]; then $engine stop "$keycloak_name" >/dev/null || true; fi
}
trap cleanup EXIT
trap 'exit 0' INT TERM

echo "Starting Keycloak..."
$engine run -d --rm --name "$keycloak_name" -p 127.0.0.1:8444:8443 \
    --env-file .dev/keycloak.env \
    -e KC_HOSTNAME=https://localhost:8444 \
    -v "$tls/tls.crt:/opt/split-brain/tls.crt:ro" \
    -v "$tls/tls.key:/opt/split-brain/tls.key:ro" \
    -v "$root/deploy/dev/split-brain-realm.json:/opt/keycloak/data/import/split-brain-realm.json:ro" \
    "$keycloak_image" start-dev --import-realm \
    --https-certificate-file=/opt/split-brain/tls.crt \
    --https-certificate-key-file=/opt/split-brain/tls.key >/dev/null
keycloak_started=1

SPLIT_BRAIN_LISTEN=127.0.0.1:8443 \
    SPLIT_BRAIN_TLS_CERT=$tls/tls.crt \
    SPLIT_BRAIN_TLS_KEY=$tls/tls.key \
    api/target/debug/split-brain-api &
pids+=($!)

(
    cd web
    SPLIT_BRAIN_DEV_TLS_CERT=$tls/tls.crt SPLIT_BRAIN_DEV_TLS_KEY=$tls/tls.key \
        NODE_EXTRA_CA_CERTS=$tls/tls.crt exec node_modules/.bin/vite
) &
pids+=($!)

running() {
    local pid
    for pid in "${pids[@]}"; do kill -0 "$pid" 2>/dev/null || return 1; done
    [[ $($engine inspect -f '{{.State.Running}}' "$keycloak_name" 2>/dev/null) == true ]]
}

wait_for() {
    local tries=0
    until curl -fsS -o /dev/null --cacert "$tls/tls.crt" "$1" 2>/dev/null; do
        running || { echo "A process stopped while waiting for $1" >&2; exit 1; }
        ((++tries < 180)) || { echo "Timed out waiting for $1" >&2; exit 1; }
        sleep 1
    done
}
wait_for https://localhost:5173/api/v1/health
wait_for https://localhost:8444/realms/split-brain/.well-known/openid-configuration

cat <<MESSAGE

Split Brain is running. Press Ctrl-C to stop.

  Web app   https://localhost:5173
  API       https://localhost:8443/api/v1/health
  Keycloak  https://localhost:8444  (admin password in .dev/keycloak.env)

Your browser will warn about the local certificate ($tls/tls.crt).

MESSAGE

while running; do sleep 1; done
echo "A process stopped; shutting down." >&2
exit 1
