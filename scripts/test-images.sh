#!/usr/bin/env bash
# Runs the built images the way OpenShift does (arbitrary user ID, read-only
# root, no capabilities) and checks them over HTTPS.
set -euo pipefail
cd "$(dirname "$0")/.."
engine=${ENGINE:-podman}
version=$(cat VERSION)
uid=1000660000
work=$PWD/.dev/image-test
api=split-brain-test-api
web=split-brain-test-web
mcp=split-brain-test-mcp
started=()

fail() {
    echo "image test failed: $1" >&2
    for name in ${started[@]+"${started[@]}"}; do $engine logs "$name" >&2 || true; done
    exit 1
}
cleanup() {
    for name in ${started[@]+"${started[@]}"}; do $engine rm -f "$name" >/dev/null 2>&1 || true; done
    rm -rf "$work"
}
trap cleanup EXIT

mkdir -p .dev
chmod 700 .dev
scripts/dev-cert.sh "$work/tls"

start() { # name image [extra arguments]
    local name=$1 image=$2
    shift 2
    $engine run -d --name "$name" --platform linux/amd64 --user "$uid:0" --read-only \
        --cap-drop all --security-opt no-new-privileges -p 127.0.0.1::8443 \
        -v "$work/tls:/etc/split-brain/tls:ro" "$@" "$image:$version" >/dev/null
    started+=("$name")
}
url() { echo "https://localhost:$($engine port "$1" 8443/tcp | head -1 | sed 's/.*://')"; }
get() { curl -fsS --max-time 10 --cacert "$work/tls/tls.crt" "$@"; }
wait_for() {
    local tries=0
    until get -o /dev/null "$1" 2>/dev/null; do
        ((++tries < 60)) || fail "no answer from $1"
        sleep 1
    done
}

for image in api web mcp; do
    platform=$($engine image inspect -f '{{.Os}}/{{.Architecture}}' "$image:$version")
    [[ $platform == linux/amd64 ]] || fail "$image is $platform"
done

# The data directory is a volume in a deployment. Nothing here talks to
# Keycloak, so its address only has to be well formed.
start $api api --tmpfs /var/lib/split-brain:rw,mode=1777 \
    -e SPLIT_BRAIN_DATA_DIR=/var/lib/split-brain \
    -e SPLIT_BRAIN_KEYCLOAK_URL=https://keycloak.invalid \
    -e SPLIT_BRAIN_KEYCLOAK_REALM=split-brain \
    -e SPLIT_BRAIN_TLS_CERT=/etc/split-brain/tls/tls.crt \
    -e SPLIT_BRAIN_TLS_KEY=/etc/split-brain/tls/tls.key
start $web web --tmpfs /tmp -e SPLIT_BRAIN_CERT_CHECK_SECONDS=1 \
    -e SPLIT_BRAIN_KEYCLOAK_URL=https://keycloak.invalid/auth \
    -e SPLIT_BRAIN_KEYCLOAK_REALM=split-brain \
    -e SPLIT_BRAIN_API_URL=https://api.invalid
# The MCP server only needs a well formed address for the API to start; the
# image's own default for where it listens is the port the others use.
start $mcp mcp \
    -e SPLIT_BRAIN_MCP_API_URL=https://api.invalid:8443 \
    -e SPLIT_BRAIN_TLS_CERT=/etc/split-brain/tls/tls.crt \
    -e SPLIT_BRAIN_TLS_KEY=/etc/split-brain/tls/tls.key

api_url=$(url $api)
web_url=$(url $web)
mcp_url=$(url $mcp)
wait_for "$api_url/api/v1/health"
wait_for "$web_url/healthz"
wait_for "$mcp_url/health"

[[ $(get "$api_url/api/v1/health") == '{"status":"ok"}' ]] || fail "unexpected health body"
[[ $(get "$mcp_url/health") == '{"status":"ok"}' ]] || fail "unexpected MCP health body"
# Every request to /mcp needs a bearer token.
[[ $(get -o /dev/null -w '%{http_code}' -X POST "$mcp_url/mcp" 2>/dev/null || true) == 401 ]] || fail "MCP accepted a request with no token"
page=$(get "$web_url/")
[[ $page == *'<title>Split Brain</title>'* ]] || fail "no index page"
[[ $(get "$web_url/some/deep/link") == "$page" ]] || fail "no single-page fallback"
headers=$(get -D - -o /dev/null "$web_url/")
grep -qi '^content-security-policy:' <<<"$headers" || fail "no security policy"
[[ $(get "$web_url/config.json") == '{"keycloakUrl":"https://keycloak.invalid/auth","realm":"split-brain","clientId":"split-brain-web","apiUrl":"https://api.invalid"}' ]] ||
    fail "unexpected config.json"
grep -qi "^content-security-policy:.*connect-src 'self' https://keycloak.invalid https://api.invalid;" <<<"$headers" ||
    fail "security policy does not name Keycloak and the API"
asset=$(grep -o '/assets/[^"]*\.js' <<<"$page")
get -o /dev/null "$web_url$asset" || fail "script not served"
for name in $api $web $mcp; do
    [[ $($engine exec "$name" id -u) == "$uid" ]] || fail "$name is not running as $uid"
done

# Replace the certificate, as OpenShift does, and expect the API and the web
# app to pick it up (the API checks once a minute). The MCP server reads its
# certificate once, so it is not part of this.
scripts/dev-cert.sh "$work/tls"
echo "Waiting for both services to load a replaced certificate..."
tries=0
until get -o /dev/null "$api_url/api/v1/health" 2>/dev/null &&
    get -o /dev/null "$web_url/healthz" 2>/dev/null; do
    ((++tries < 90)) || fail "replaced certificate not picked up"
    sleep 1
done

for name in $api $web $mcp; do
    $engine stop -t 30 "$name" >/dev/null
    code=$($engine inspect -f '{{.State.ExitCode}}' "$name")
    [[ $code == 0 ]] || fail "$name exited with $code on stop"
done

echo "image tests passed"
