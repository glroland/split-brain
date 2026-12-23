#!/usr/bin/env bash
# Lints the chart and checks what it renders for each cluster.
set -euo pipefail
cd "$(dirname "$0")/.."
chart=deploy/helm/split-brain
# Placeholder hosts, so the checks do not depend on the real ones.
ocp=(-f "$chart/values-ocp.yaml" --set route.hostSuffix=.apps.example.com
    --set image.registry=registry.example.com
    --set chat.baseUrl= --set chat.model=)
k3s=(-f "$chart/values-k3s.yaml" --namespace split-brain
    --set ingress.host=split-brain.apps.example.com --set chat.baseUrl= --set chat.model=)

fail() { echo "chart test failed: $1" >&2; exit 1; }
render() { helm template split-brain "$chart" "$@"; }
count() { grep -c -- "$1" <<<"$out" || true; }
expect() { [[ $(count "$1") -eq $2 ]] || fail "expected $2 of '$1', found $(count "$1")"; }
refused() { if render "${@:2}" >/dev/null 2>&1; then fail "$1"; fi; }

helm lint --strict "$chart" -f "$chart/values-ocp.yaml"
helm lint --strict "$chart" -f "$chart/values-k3s.yaml"

# --- OpenShift -------------------------------------------------------------
out=$(render "${ocp[@]}")
expect 'kind: Route' 3
expect 'name: split-brain-ocp-pull-secret' 3
expect 'storageClassName: "lvms-vg-ai"' 1
expect 'kind: Ingress' 0
expect 'kind: ServersTransport' 0
expect 'termination: reencrypt' 3
expect 'insecureEdgeTerminationPolicy: None' 3
expect 'serving-cert-secret-name' 3
expect '^kind: ServiceAccount' 1
expect 'serviceAccountName: split-brain$' 3
expect 'automountServiceAccountToken: false' 4
expect 'runAsNonRoot: true' 3
# OpenShift assigns these.
expect 'runAsUser' 0
expect 'fsGroup' 0
expect '^  path:' 0
expect 'host: "split-brain-web.apps.example.com"' 1
expect 'host: "split-brain-api.apps.example.com"' 1
expect 'host: "split-brain-mcp.apps.example.com"' 1
expect 'kind: Deployment' 3
expect 'image: "registry.example.com/split-brain/mcp:' 1
expect 'inject-cabundle' 1
expect 'value: "split-brain-mcp.apps.example.com"' 1
expect 'SPLIT_BRAIN_CHAT' 0
expect 'SPLIT_BRAIN_API_URL' 1
expect 'value: https://split-brain-api.apps.example.com' 1
expect 'SPLIT_BRAIN_ALLOWED_ORIGINS' 1
expect 'value: https://split-brain-web.apps.example.com' 1
expect 'SPLIT_BRAIN_BASE_PATH' 0
expect 'kind: NetworkPolicy' 3
expect 'policy-group.network.openshift.io/ingress' 3
expect 'helm.sh/resource-policy: keep' 1
expect 'Prune=false,Delete=false' 1

other=$(render "${ocp[@]}" --set route.hostSuffix=-prod.apps.example.com)
grep -q 'host: "split-brain-web-prod.apps.example.com"' <<<"$other" || fail "suffix was not used as written"

refused "rendered without a platform"
refused "rendered without route.hostSuffix" "${ocp[@]}" --set route.hostSuffix=
refused "accepted both route and ingress" "${ocp[@]}" --set ingress.enabled=true
refused "accepted an own certificate without its CA" "${ocp[@]}" --set tls.api.existingSecret=own

out=$(render "${ocp[@]}" --set tls.api.existingSecret=own --set tls.api.destinationCACertificate=PEM)
expect 'serving-cert-secret-name' 2
expect 'secretName: own' 1
expect 'destinationCACertificate' 1
# The MCP server then trusts that certificate's CA, not OpenShift's.
expect 'inject-cabundle' 0
expect 'service-ca.crt: |' 1

# The MCP server can run as several copies and has its own certificate.
out=$(render "${ocp[@]}" --set mcp.replicas=3 --set tls.mcp.existingSecret=mcp-own --set tls.mcp.destinationCACertificate=PEM)
expect 'replicas: 3' 1
expect 'secretName: mcp-own' 1
expect 'serving-cert-secret-name' 2

# The chat is configured on the API only when asked for, with its key from a Secret.
refused "accepted a chat address without a model" "${ocp[@]}" --set chat.baseUrl=https://models.example.com/v1
out=$(render "${ocp[@]}" --set chat.baseUrl=https://models.example.com/v1 --set chat.model=m --set chat.apiKeySecret.name=model-key)
expect 'SPLIT_BRAIN_CHAT_BASE_URL' 1
expect 'SPLIT_BRAIN_CHAT_MODEL' 1
expect 'secretKeyRef' 1
expect 'name: "model-key"' 1
out=$(render "${ocp[@]}" --set chat.baseUrl=https://models.example.com/v1 --set chat.model=m --set chat.apiKeySecret.name=)
expect 'secretKeyRef' 0

# --- k3s -------------------------------------------------------------------
out=$(render "${k3s[@]}")
expect 'kind: Route' 0
expect 'name: split-brain-k3s-pull-secret' 3
expect '^kind: Ingress' 1
expect 'kind: ServersTransport' 3
expect 'service.serverstransport: split-brain-split-brain-api@kubernetescrd' 1
expect 'serverName: split-brain-api.split-brain.svc' 1
expect 'openshift' 0
expect '^kind: ServiceAccount' 1
expect 'serviceAccountName: split-brain$' 3
expect 'automountServiceAccountToken: false' 4
expect 'runAsNonRoot: true' 3
expect 'runAsUser: 10001' 2
expect 'runAsUser: 101' 1
expect 'fsGroup' 3
expect 'readOnlyRootFilesystem: true' 3
expect 'kind: NetworkPolicy' 3
expect 'app.kubernetes.io/name: traefik' 3
expect 'value: "split-brain.apps.example.com"' 1
expect 'value: "/split-brain"' 1
# One host, so no cross-origin calls.
expect 'SPLIT_BRAIN_ALLOWED_ORIGINS' 0
expect 'SPLIT_BRAIN_API_URL$' 0
# The MCP server trusts the private CA, and sees only its certificate.
expect 'key: ca.crt, path: service-ca.crt' 1

refused "accepted an Ingress without a CA" "${k3s[@]}" --set tls.caSecret=

# The dev sign-in, which takes no password, never reaches a cluster.
for values in ocp k3s; do
    ! grep -q DEV_SIGN_IN "$chart/values-$values.yaml" || fail "values-$values.yaml names the dev sign-in"
done
! grep -rq DEV_SIGN_IN "$chart/templates" || fail "the chart names the dev sign-in"

echo "chart tests passed"
