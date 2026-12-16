# shellcheck shell=bash
# Sourced by deploy-k3s.sh and create-secrets.sh: points KUBECONFIG at the
# "evolved" k3s cluster. Its kubeconfig lives in the home-utils repo, looked up
# in order:
#   1. ~/Projects/github.com/home-utils/evolved/k3s/kubeconfigs/evolved
#   2. ../home-utils/evolved/k3s/kubeconfigs/evolved (relative to this repo)
# Override with KUBECONFIG_FILE=/path/to/kubeconfig.
#
# Sign-in is SSO (OIDC): the kubeconfig runs `kubectl oidc-login`, which opens
# a browser the first time and whenever its cached token expires.
use_k3s_kubeconfig() {
    local rel=home-utils/evolved/k3s/kubeconfigs/evolved
    local repo candidate
    repo=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
    KUBECONFIG=${KUBECONFIG_FILE:-}
    for candidate in "$HOME/Projects/github.com/$rel" "$repo/../$rel"; do
        [[ -n $KUBECONFIG ]] && break
        if [[ -f $candidate ]]; then KUBECONFIG=$candidate; fi
    done
    [[ -f $KUBECONFIG ]] || { echo "error: k3s kubeconfig not found; set KUBECONFIG_FILE" >&2; exit 1; }
    export KUBECONFIG
    kubectl oidc-login --help >/dev/null 2>&1 || {
        echo "error: kubectl plugin 'oidc-login' (kubelogin) is not installed" >&2
        exit 1
    }
    echo "Using kubeconfig: $KUBECONFIG"
}
