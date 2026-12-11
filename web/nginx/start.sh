#!/bin/sh
# Runs nginx, reloading it when the certificate files are replaced.
set -eu

tls=/etc/split-brain/tls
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
