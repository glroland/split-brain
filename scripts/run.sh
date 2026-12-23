#!/usr/bin/env bash
# Runs the API, the web app or the MCP server on this machine, in the foreground.
# Usage: scripts/run.sh api|web|mcp
#
# No Keycloak by default: the API takes fixed dev tokens, and the web app signs
# in as DEV_USER (dev-admin or dev-user). Set KEYCLOAK=1 to sign in through the
# local Keycloak instead.
#
# Plain HTTP by default, which is for local development only. Set DEV_TLS=1
# for HTTPS with a throwaway local certificate (`make dev` does).
set -euo pipefail
cd "$(dirname "$0")/.."
tls=$PWD/.dev/tls
api_port=${API_PORT:-8443}
web_port=${WEB_PORT:-5173}
mcp_port=${MCP_PORT:-8445}

mkdir -p .dev target/data
chmod 700 .dev
# The local Keycloak's certificate is this one too.
openssl x509 -checkend 86400 -noout -in "$tls/tls.crt" >/dev/null 2>&1 || scripts/dev-cert.sh "$tls"

api_common=(SPLIT_BRAIN_DATA_DIR="$PWD/target/data")
dev_token=
if [[ ${KEYCLOAK:-} == 1 ]]; then
    # make run-keycloak or make dev provides the Keycloak these point to.
    api_common+=(SPLIT_BRAIN_KEYCLOAK_URL=https://localhost:8444 SPLIT_BRAIN_KEYCLOAK_REALM=split-brain
        SPLIT_BRAIN_KEYCLOAK_CA_FILE="$tls/tls.crt")
else
    api_common+=(SPLIT_BRAIN_DEV_SIGN_IN=true)
    dev_token=${DEV_USER:-dev-admin}
fi

if [[ ${DEV_TLS:-} == 1 ]]; then
    api_env=(SPLIT_BRAIN_TLS_CERT="$tls/tls.crt" SPLIT_BRAIN_TLS_KEY="$tls/tls.key")
    mcp_env=(SPLIT_BRAIN_TLS_CERT="$tls/tls.crt" SPLIT_BRAIN_TLS_KEY="$tls/tls.key"
        SPLIT_BRAIN_MCP_API_URL=https://localhost:"$api_port" SPLIT_BRAIN_MCP_API_CA_FILE="$tls/tls.crt")
    web_env=(SPLIT_BRAIN_DEV_TLS_CERT="$tls/tls.crt" SPLIT_BRAIN_DEV_TLS_KEY="$tls/tls.key"
        SPLIT_BRAIN_DEV_API_SCHEME=https NODE_EXTRA_CA_CERTS="$tls/tls.crt")
else
    api_env=(SPLIT_BRAIN_INSECURE_HTTP=true)
    mcp_env=(SPLIT_BRAIN_INSECURE_HTTP=true SPLIT_BRAIN_MCP_API_URL=http://localhost:"$api_port")
    web_env=(SPLIT_BRAIN_DEV_API_SCHEME=http)
fi

# Each branch ends in exec, so signals and process IDs reach the program itself.
case ${1:-} in
api)
    (cd api && cargo build --locked)
    exec env SPLIT_BRAIN_LISTEN=127.0.0.1:"$api_port" "${api_common[@]}" "${api_env[@]}" api/target/debug/split-brain-api
    ;;
mcp)
    (cd mcp && cargo build --locked)
    exec env SPLIT_BRAIN_MCP_LISTEN=127.0.0.1:"$mcp_port" "${mcp_env[@]}" mcp/target/debug/split-brain-mcp
    ;;
web)
    [[ -x web/node_modules/.bin/vite ]] || (cd web && npm ci --no-audit --no-fund)
    cd web
    exec env SPLIT_BRAIN_DEV_API_PORT="$api_port" SPLIT_BRAIN_DEV_WEB_PORT="$web_port" \
        SPLIT_BRAIN_DEV_TOKEN="$dev_token" \
        "${web_env[@]}" node_modules/.bin/vite
    ;;
*)
    echo "usage: $0 api|web|mcp" >&2
    exit 2
    ;;
esac
