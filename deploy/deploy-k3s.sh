#!/usr/bin/env bash
# Deploys split-brain to production, the "evolved" k3s cluster, with Helm
# (values-k3s.yaml). Run deploy/create-secrets.sh k3s first.
#
# Optional environment:
#   NAMESPACE        target namespace (default: split-brain)
#   IMAGE_TAG        overrides image.tag from values-k3s.yaml
#   HELM_ARGS        extra args for helm, e.g. HELM_ARGS="--dry-run"
#   TIMEOUT          how long to wait for each Deployment (default: 10m)
#   KUBECONFIG_FILE  see k3s-kubeconfig.sh
#
# It waits until all three Deployments have rolled out, and exits non-zero,
# with pod details, if one does not.
set -euo pipefail

script_dir=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
chart=$script_dir/helm/split-brain
NAMESPACE=${NAMESPACE:-split-brain}
RELEASE=split-brain
TIMEOUT=${TIMEOUT:-10m}

for tool in kubectl helm; do
    command -v "$tool" >/dev/null 2>&1 || { echo "error: $tool is not installed" >&2; exit 1; }
done
# shellcheck source=deploy/k3s-kubeconfig.sh
. "$script_dir/k3s-kubeconfig.sh"
use_k3s_kubeconfig

echo "Checking cluster access (SSO sign-in may open your browser)..."
kubectl get namespace >/dev/null || { echo "error: cannot reach the cluster" >&2; exit 1; }
echo "Cluster:   $(kubectl config view --minify -o 'jsonpath={.clusters[0].cluster.server}')"
echo "Namespace: $NAMESPACE"

for secret in ca api-tls web-tls mcp-tls; do
    kubectl get secret "$RELEASE-$secret" --namespace "$NAMESPACE" >/dev/null 2>&1 || {
        echo "error: Secret $RELEASE-$secret is missing; run deploy/create-secrets.sh k3s" >&2
        exit 1
    }
done

extra=()
[[ -z ${IMAGE_TAG:-} ]] || extra+=(--set-string "image.tag=$IMAGE_TAG")
# shellcheck disable=SC2206
extra+=(${HELM_ARGS:-})
dry_run=
[[ " ${HELM_ARGS:-} " != *" --dry-run"* ]] || dry_run=1

# k3s enforces no pod security rules by itself. Hold the namespace to the
# strictest standard, which is what OpenShift's default policy amounts to.
[[ -n $dry_run ]] || kubectl label namespace "$NAMESPACE" --overwrite \
    pod-security.kubernetes.io/enforce=restricted

# bash 3.2 (macOS) with set -u calls an empty array unbound.
helm upgrade --install "$RELEASE" "$chart" --namespace "$NAMESPACE" \
    -f "$chart/values-k3s.yaml" ${extra[@]+"${extra[@]}"}
[[ -z $dry_run ]] || exit 0

failed=()
for component in api web mcp; do
    kubectl rollout status "deployment/$RELEASE-$component" --namespace "$NAMESPACE" \
        --timeout="$TIMEOUT" || failed+=("$RELEASE-$component")
done

echo
kubectl get pods,svc,ingress --namespace "$NAMESPACE"

if [[ ${#failed[@]} -gt 0 ]]; then
    echo >&2
    echo "error: rollout did not finish: ${failed[*]}" >&2
    kubectl describe pods --namespace "$NAMESPACE" >&2 || true
    for name in "${failed[@]}"; do
        echo "--- last log lines: $name ---" >&2
        kubectl logs "deployment/$name" --namespace "$NAMESPACE" --tail=50 >&2 || true
    done
    exit 1
fi
echo
echo "All pods are up."
