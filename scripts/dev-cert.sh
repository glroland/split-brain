#!/usr/bin/env bash
# Writes a throwaway certificate for localhost to the given directory, for
# local development and tests only. Deployments use OpenShift's certificates.
set -euo pipefail
dir=$1
mkdir -p "$dir"
openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:prime256v1 -nodes -days 90 \
    -subj /CN=localhost \
    -addext subjectAltName=DNS:localhost,IP:127.0.0.1 \
    -addext basicConstraints=critical,CA:FALSE \
    -addext extendedKeyUsage=serverAuth \
    -keyout "$dir/tls.key" -out "$dir/tls.crt" 2>/dev/null
# Containers read these as another user ID. The directory keeps others out.
chmod 700 "$dir"
chmod 644 "$dir/tls.key" "$dir/tls.crt"
