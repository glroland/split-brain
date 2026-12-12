#!/usr/bin/env bash
# Runs the API, web app, MCP server and a throwaway Keycloak on this machine over HTTPS.
set -euo pipefail
cd "$(dirname "$0")/.."
root=$PWD
engine=${ENGINE:-podman}
keycloak_name=split-brain-dev-keycloak
tls=$root/.dev/tls
export API_PORT=${API_PORT:-8443} WEB_PORT=${WEB_PORT:-5173} MCP_PORT=${MCP_PORT:-8445} DEV_TLS=1

mkdir -p .dev
chmod 700 .dev
openssl x509 -checkend 86400 -noout -in "$tls/tls.crt" >/dev/null 2>&1 || scripts/dev-cert.sh "$tls"

(cd api && cargo build --locked)
(cd mcp && cargo build --locked)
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
scripts/keycloak.sh start "$keycloak_name" 8444
keycloak_started=1

scripts/run.sh api &
pids+=($!)
scripts/run.sh web &
pids+=($!)
scripts/run.sh mcp &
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
wait_for https://localhost:$WEB_PORT/api/v1/health
wait_for https://localhost:$MCP_PORT/health
wait_for https://localhost:8444/realms/split-brain/.well-known/openid-configuration

cat <<MESSAGE

Split Brain is running. Press Ctrl-C to stop.

  Web app   https://localhost:$WEB_PORT
  API       https://localhost:$API_PORT/api/v1/health
  MCP       https://localhost:$MCP_PORT/mcp  (send an access token as a bearer token)
  Keycloak  https://localhost:8444  (admin password in .dev/keycloak.env)

Dev users dev-admin (system admin) and dev-user, with passwords in .dev/secrets.env.

Your browser will warn about the local certificate ($tls/tls.crt).

MESSAGE

while running; do sleep 1; done
echo "A process stopped; shutting down." >&2
exit 1
