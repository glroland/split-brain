#!/usr/bin/env bash
# Lints the chart and checks what it renders.
set -euo pipefail
cd "$(dirname "$0")/.."
chart=deploy/helm/split-brain
host=(--set route.host=split-brain.example.com)

fail() { echo "chart test failed: $1" >&2; exit 1; }
render() { helm template split-brain "$chart" "$@"; }
count() { grep -c -- "$1" <<<"$out" || true; }
expect() { [[ $(count "$1") -eq $2 ]] || fail "expected $2 of '$1', found $(count "$1")"; }

helm lint --strict "$chart" "${host[@]}"

out=$(render "${host[@]}")
expect 'kind: Route' 2
expect 'termination: reencrypt' 2
expect 'insecureEdgeTerminationPolicy: None' 2
expect 'serving-cert-secret-name' 2
expect 'runAsNonRoot: true' 2
expect 'runAsUser' 0
expect 'path: /api$' 1
expect 'helm.sh/resource-policy: keep' 1

if render >/dev/null 2>&1; then fail "rendered without route.host"; fi
if render "${host[@]}" --set tls.api.existingSecret=own >/dev/null 2>&1; then
    fail "accepted an own certificate without its CA"
fi

out=$(render "${host[@]}" --set tls.api.existingSecret=own --set tls.api.destinationCACertificate=PEM)
expect 'serving-cert-secret-name' 1
expect 'secretName: own' 1
expect 'destinationCACertificate' 1

echo "chart tests passed"
