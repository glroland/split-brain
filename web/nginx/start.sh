#!/bin/sh
# Writes /config.json and the content security policy from the environment,
# then runs nginx, reloading it when the certificate files are replaced.
#
#   SPLIT_BRAIN_KEYCLOAK_URL    required, such as https://keycloak.example.com
#   SPLIT_BRAIN_KEYCLOAK_REALM  required
#   SPLIT_BRAIN_WEB_CLIENT_ID   default split-brain-web
#   SPLIT_BRAIN_API_URL         the API's own address; empty means this host
#   SPLIT_BRAIN_BASE_PATH       the path a proxy serves the app under, such as
#                               /split-brain, stripping it before it gets here
set -eu

tls=/etc/split-brain/tls
out=/tmp/split-brain

die() {
    echo "split-brain-web: $1" >&2
    exit 1
}

# An address goes into JSON and a header, so it must hold nothing that could
# end either: http(s), then only letters, digits and . _ ~ : / % -
check_url() { # name value
    case $2 in
    http://* | https://*) ;;
    *) die "$1 must start with https:// or http://" ;;
    esac
    case $2 in
    *[!A-Za-z0-9._~:/%-]*) die "$1 holds a character that is not allowed in an address" ;;
    esac
}
# The part a content security policy names: scheme, host and port.
origin_of() { printf '%s\n' "$1" | sed 's|^\([a-z]*://[^/?#]*\).*|\1|'; }

keycloak_url=${SPLIT_BRAIN_KEYCLOAK_URL:-}
realm=${SPLIT_BRAIN_KEYCLOAK_REALM:-}
client_id=${SPLIT_BRAIN_WEB_CLIENT_ID:-split-brain-web}
api_url=${SPLIT_BRAIN_API_URL:-}
[ -n "$keycloak_url" ] || die "SPLIT_BRAIN_KEYCLOAK_URL must be set"
[ -n "$realm" ] || die "SPLIT_BRAIN_KEYCLOAK_REALM must be set"
check_url SPLIT_BRAIN_KEYCLOAK_URL "$keycloak_url"
case "$realm$client_id" in
*[!A-Za-z0-9._-]*) die "the realm and client ID may hold only letters, digits, . _ and -" ;;
esac
connect="'self' $(origin_of "$keycloak_url")"
if [ -n "$api_url" ]; then
    check_url SPLIT_BRAIN_API_URL "$api_url"
    connect="$connect $(origin_of "$api_url")"
fi

base=${SPLIT_BRAIN_BASE_PATH:-}
base=${base%/}
case $base in
'') ;;
*[!A-Za-z0-9._~/-]* | *//*) die "SPLIT_BRAIN_BASE_PATH must be a plain path, such as /split-brain" ;;
/*) ;;
*) die "SPLIT_BRAIN_BASE_PATH must start with /" ;;
esac

mkdir -p "$out"
# The page is reached at any depth, so its own files are named from the base.
sed -e "s|=\"\./|=\"$base/|g" \
    -e "s|name=\"split-brain-base\" content=\"\"|name=\"split-brain-base\" content=\"$base\"|" \
    "${SPLIT_BRAIN_WEB_ROOT:-/usr/share/nginx/html}/index.html" >"$out/index.html"
printf '{"keycloakUrl":"%s","realm":"%s","clientId":"%s","apiUrl":"%s"}\n' \
    "$keycloak_url" "$realm" "$client_id" "$api_url" >"$out/config.json"
printf '%s\n' "add_header Content-Security-Policy \"default-src 'self'; connect-src $connect; img-src 'self' blob:; object-src 'none'; base-uri 'none'; form-action 'self'; frame-ancestors 'none'\" always;" >"$out/csp.conf"
interval="${SPLIT_BRAIN_CERT_CHECK_SECONDS:-60}"

fingerprint() {
    cat "$tls/tls.crt" "$tls/tls.key" 2>/dev/null | sha256sum
}

(
    loaded=$(fingerprint)
    while sleep "$interval"; do
        current=$(fingerprint)
        if [ "$current" != "$loaded" ] && nginx -t -q && nginx -s reload; then
            loaded=$current
        fi
    done
) &

exec nginx -g 'daemon off;'
