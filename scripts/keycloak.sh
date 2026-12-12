#!/usr/bin/env bash
# Runs the throwaway Keycloak for local development and tests.
# Usage: scripts/keycloak.sh run|start [NAME PORT]|wait PORT|stop NAME
#   run    in the foreground, on port 8444 (make run-keycloak)
#   start  detached, for make dev and make test-keycloak
#   wait   until the dev realm answers on PORT
#   stop   removes a container started with start
set -euo pipefail
cd "$(dirname "$0")/.."
root=$PWD
engine=${ENGINE:-podman}
image=quay.io/keycloak/keycloak:26.6.4
tls=$root/.dev/tls

launch() { # name port detach-flag
    local name=$1 port=$2 detach=$3
    mkdir -p .dev
    chmod 700 .dev
    openssl x509 -checkend 86400 -noout -in "$tls/tls.crt" >/dev/null 2>&1 || scripts/dev-cert.sh "$tls"
    if [[ ! -f .dev/keycloak.env ]]; then
        (umask 077 && printf 'KC_BOOTSTRAP_ADMIN_USERNAME=admin\nKC_BOOTSTRAP_ADMIN_PASSWORD=%s\n' \
            "$(openssl rand -hex 16)" >.dev/keycloak.env)
    fi
    scripts/dev-realm.sh
    # shellcheck disable=SC2086
    exec $engine run $detach --rm --name "$name" -p 127.0.0.1:"$port":8443 \
        --env-file .dev/keycloak.env \
        -e KC_HOSTNAME=https://localhost:"$port" \
        -v "$tls/tls.crt:/opt/split-brain/tls.crt:ro" \
        -v "$tls/tls.key:/opt/split-brain/tls.key:ro" \
        -v "$root/.dev/realm/split-brain-realm.json:/opt/keycloak/data/import/split-brain-realm.json:ro" \
        "$image" start-dev --import-realm \
        --https-certificate-file=/opt/split-brain/tls.crt \
        --https-certificate-key-file=/opt/split-brain/tls.key
}

case ${1:-} in
run) launch split-brain-dev-keycloak 8444 "" ;;
start) launch "${2:?name}" "${3:?port}" -d >/dev/null ;;
wait)
    port=${2:?port}
    tries=0
    until curl -fsS -o /dev/null --cacert "$tls/tls.crt" \
        "https://localhost:$port/realms/split-brain/.well-known/openid-configuration" 2>/dev/null; do
        ((++tries < 180)) || { echo "Timed out waiting for Keycloak on port $port" >&2; exit 1; }
        sleep 1
    done
    ;;
stop) $engine stop "${2:?name}" >/dev/null 2>&1 || true ;;
*)
    echo "usage: $0 run|start NAME PORT|wait PORT|stop NAME" >&2
    exit 2
    ;;
esac
