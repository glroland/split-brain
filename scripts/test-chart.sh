#!/usr/bin/env bash
# Lints the chart and checks what it renders.
set -euo pipefail
cd "$(dirname "$0")/.."
chart=deploy/helm/split-brain
host=(--set route.hostSuffix=.apps.example.com)

fail() { echo "chart test failed: $1" >&2; exit 1; }
render() { helm template split-brain "$chart" "$@"; }
count() { grep -c -- "$1" <<<"$out" || true; }
expect() { [[ $(count "$1") -eq $2 ]] || fail "expected $2 of '$1', found $(count "$1")"; }

helm lint --strict "$chart" "${host[@]}"

out=$(render "${host[@]}")
expect 'kind: Route' 3
expect 'termination: reencrypt' 3
expect 'insecureEdgeTerminationPolicy: None' 3
expect 'serving-cert-secret-name' 3
expect 'runAsNonRoot: true' 3
expect 'runAsUser' 0
expect '^  path:' 0
expect 'host: "split-brain-web.apps.example.com"' 1
expect 'host: "split-brain-api.apps.example.com"' 1
expect 'host: "split-brain-mcp.apps.example.com"' 1
expect 'kind: Deployment' 3
expect 'image: "registry.example.com/split-brain/mcp:' 1
expect 'inject-cabundle' 1
expect 'SPLIT_BRAIN_MCP_ALLOWED_HOSTS' 1
expect 'value: "split-brain-mcp.apps.example.com"' 1
expect 'SPLIT_BRAIN_CHAT' 0
expect 'SPLIT_BRAIN_API_URL' 1
other=$(render --set route.hostSuffix=-prod.apps.example.com)
grep -q 'host: "split-brain-web-prod.apps.example.com"' <<<"$other" || fail "suffix was not used as written"
expect 'value: https://split-brain-api.apps.example.com' 1
expect 'SPLIT_BRAIN_ALLOWED_ORIGINS' 1
expect 'value: https://split-brain-web.apps.example.com' 1
expect 'helm.sh/resource-policy: keep' 1

if render >/dev/null 2>&1; then fail "rendered without route.hostSuffix"; fi
if render "${host[@]}" --set tls.api.existingSecret=own >/dev/null 2>&1; then
    fail "accepted an own certificate without its CA"
fi

out=$(render "${host[@]}" --set tls.api.existingSecret=own --set tls.api.destinationCACertificate=PEM)
expect 'serving-cert-secret-name' 2
expect 'secretName: own' 1
expect 'destinationCACertificate' 1
# The MCP server then trusts that certificate's CA, not OpenShift's.
expect 'inject-cabundle' 0
expect 'service-ca.crt: |' 1

# The MCP server can run as several copies and has its own certificate.
out=$(render "${host[@]}" --set mcp.replicas=3 --set tls.mcp.existingSecret=mcp-own --set tls.mcp.destinationCACertificate=PEM)
expect 'replicas: 3' 1
expect 'secretName: mcp-own' 1
expect 'serving-cert-secret-name' 2

# The chat is configured on the API only when asked for, with its key from a Secret.
if render "${host[@]}" --set chat.baseUrl=https://models.example.com/v1 >/dev/null 2>&1; then
    fail "accepted a chat address without a model"
fi
out=$(render "${host[@]}" --set chat.baseUrl=https://models.example.com/v1 --set chat.model=m --set chat.apiKeySecret.name=model-key)
expect 'SPLIT_BRAIN_CHAT_BASE_URL' 1
expect 'SPLIT_BRAIN_CHAT_MODEL' 1
expect 'secretKeyRef' 1
expect 'name: "model-key"' 1
out=$(render "${host[@]}" --set chat.baseUrl=https://models.example.com/v1 --set chat.model=m)
expect 'secretKeyRef' 0

echo "chart tests passed"
