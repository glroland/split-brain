#!/usr/bin/env bash
# Runs the API or the web app on this machine, in the foreground.
# Usage: scripts/run.sh api|web
#
# Plain HTTP by default, which is for local development only. Set DEV_TLS=1
# for HTTPS with a throwaway local certificate (`make dev` does).
set -euo pipefail
cd "$(dirname "$0")/.."
tls=$PWD/.dev/tls
api_port=${API_PORT:-8443}
web_port=${WEB_PORT:-5173}

if [[ ${DEV_TLS:-} == 1 ]]; then
    mkdir -p .dev
    chmod 700 .dev
    openssl x509 -checkend 86400 -noout -in "$tls/tls.crt" >/dev/null 2>&1 || scripts/dev-cert.sh "$tls"
    api_env=(SPLIT_BRAIN_TLS_CERT="$tls/tls.crt" SPLIT_BRAIN_TLS_KEY="$tls/tls.key")
    web_env=(SPLIT_BRAIN_DEV_TLS_CERT="$tls/tls.crt" SPLIT_BRAIN_DEV_TLS_KEY="$tls/tls.key"
        SPLIT_BRAIN_DEV_API_SCHEME=https NODE_EXTRA_CA_CERTS="$tls/tls.crt")
else
    api_env=(SPLIT_BRAIN_INSECURE_HTTP=true)
    web_env=(SPLIT_BRAIN_DEV_API_SCHEME=http)
fi

# Each branch ends in exec, so signals and process IDs reach the program itself.
case ${1:-} in
api)
    (cd api && cargo build --locked)
    exec env SPLIT_BRAIN_LISTEN=127.0.0.1:"$api_port" "${api_env[@]}" api/target/debug/split-brain-api
    ;;
web)
    [[ -x web/node_modules/.bin/vite ]] || (cd web && npm ci --no-audit --no-fund)
    cd web
    exec env SPLIT_BRAIN_DEV_API_PORT="$api_port" SPLIT_BRAIN_DEV_WEB_PORT="$web_port" \
        "${web_env[@]}" node_modules/.bin/vite
    ;;
*)
    echo "usage: $0 api|web" >&2
    exit 2
    ;;
esac
