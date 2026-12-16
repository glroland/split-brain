#!/usr/bin/env bash
# Creates or updates the Secrets the split-brain chart reads.
#
#   deploy/create-secrets.sh ocp   OpenShift, the cluster `oc` is logged in to
#   deploy/create-secrets.sh k3s   the "evolved" k3s cluster (production)
#
# Both: split-brain-secrets, holding the chat model's API key, and
# split-brain-<ocp|k3s>-pull-secret, for pulling the images. For the latter,
# give the path of the registry's pull secret (a Secret YAML holding
# .dockerconfigjson). Keep that file outside this repository.
# k3s only: a private certificate authority (split-brain-ca) and a certificate
# for each service (split-brain-{api,web,mcp}-tls). OpenShift issues those
# itself. The authority's private key is thrown away after signing, so
# renewing replaces the authority and all three certificates together.
#
# Run it again within 30 days of the certificates expiring, or with ROTATE=1
# to replace them now. Nothing secret is echoed or put on a command line.
#
# Optional environment:
#   NAMESPACE        default: split-brain
#   PULL_SECRET_FILE skips the question for the pull secret's file
#   KUBECONFIG_FILE  k3s only; default: the home-utils repo's kubeconfig
set -euo pipefail

NAMESPACE=${NAMESPACE:-split-brain}
RELEASE=split-brain
DAYS=730
components=(api web mcp)
script_dir=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)

die() { echo "error: $*" >&2; exit 1; }

platform=${1:-}
case $platform in
    ocp) cli=oc ;;
    k3s)
        cli=kubectl
        # shellcheck source=deploy/k3s-kubeconfig.sh
        . "$script_dir/k3s-kubeconfig.sh"
        use_k3s_kubeconfig
        ;;
    *) die "say which cluster: $0 ocp | k3s" ;;
esac
command -v "$cli" >/dev/null 2>&1 || die "$cli is not installed"
"$cli" get namespace >/dev/null || die "cannot reach the cluster"

echo "Cluster:   $("$cli" config view --minify -o 'jsonpath={.clusters[0].cluster.server}')"
echo "Namespace: $NAMESPACE"
read -r -p "Create or update Secrets there? [y/N] " answer
[[ $answer == [yY] || $answer == [yY][eE][sS] ]] || { echo "Cancelled."; exit 0; }

"$cli" get namespace "$NAMESPACE" >/dev/null 2>&1 || "$cli" create namespace "$NAMESPACE"

apply() { "$cli" apply --namespace "$NAMESPACE" -f - >/dev/null; }

read -r -s -p "Chat model API key (blank to keep what is there, or for none): " key
echo
if [[ -n $key ]]; then
    printf %s "$key" \
        | "$cli" create secret generic "$RELEASE-secrets" --namespace "$NAMESPACE" \
            --from-file=apiKey=/dev/stdin --dry-run=client -o yaml \
        | apply
    echo "Saved $RELEASE-secrets. Restart the API to pick up a changed key."
fi
unset key

pull_file=${PULL_SECRET_FILE:-}
if [[ -z $pull_file ]]; then
    read -r -p "Pull secret YAML file (blank to keep what is there, or for none): " pull_file
fi
if [[ -n $pull_file ]]; then
    pull_file=${pull_file/#\~\//$HOME/}
    [[ -f $pull_file ]] || die "no such file: $pull_file"
    config=$(awk '$1 == ".dockerconfigjson:" { gsub(/"/, "", $2); print $2; exit }' "$pull_file")
    [[ -n $config ]] || die "$pull_file holds no .dockerconfigjson"
    # The name is this cluster's, whatever the file calls it.
    printf %s "$config" | base64 -d \
        | "$cli" create secret generic "$RELEASE-$platform-pull-secret" --namespace "$NAMESPACE" \
            --type=kubernetes.io/dockerconfigjson --from-file=.dockerconfigjson=/dev/stdin \
            --dry-run=client -o yaml \
        | apply
    unset config
    echo "Saved $RELEASE-$platform-pull-secret."
fi

[[ $platform == k3s ]] || exit 0

command -v openssl >/dev/null 2>&1 || die "openssl is not installed"
umask 077
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

# Whether a Secret's certificate is there and good for 30 more days.
current() { # secret key
    "$cli" get secret "$1" --namespace "$NAMESPACE" -o "jsonpath={.data.${2//./\\.}}" 2>/dev/null \
        | base64 -d 2>/dev/null \
        | openssl x509 -noout -checkend $((30 * 24 * 3600)) >/dev/null 2>&1
}

renew=${ROTATE:-}
current "$RELEASE-ca" ca.crt || renew=1
for c in "${components[@]}"; do current "$RELEASE-$c-tls" tls.crt || renew=1; done
if [[ -z $renew ]]; then
    echo "The certificates are all good for more than 30 days; left as they are."
    exit 0
fi

new_key() { openssl ecparam -name prime256v1 -genkey -noout -out "$1"; }

new_key "$work/ca.key"
openssl req -x509 -new -key "$work/ca.key" -days "$DAYS" -subj "/CN=split-brain CA" \
    -addext basicConstraints=critical,CA:TRUE,pathlen:0 \
    -addext keyUsage=critical,keyCertSign \
    -out "$work/ca.crt"

for c in "${components[@]}"; do
    name=$RELEASE-$c
    new_key "$work/$c.key"
    openssl req -new -key "$work/$c.key" -subj "/CN=$name" -out "$work/$c.csr"
    cat >"$work/$c.ext" <<EXT
basicConstraints=critical,CA:FALSE
keyUsage=critical,digitalSignature
extendedKeyUsage=serverAuth
subjectAltName=DNS:$name.$NAMESPACE.svc,DNS:$name.$NAMESPACE.svc.cluster.local
EXT
    openssl x509 -req -in "$work/$c.csr" -CA "$work/ca.crt" -CAkey "$work/ca.key" \
        -set_serial "0x$(openssl rand -hex 16)" -days "$DAYS" \
        -extfile "$work/$c.ext" -out "$work/$c.crt" 2>/dev/null
done

"$cli" create secret generic "$RELEASE-ca" --namespace "$NAMESPACE" \
    --from-file=ca.crt="$work/ca.crt" --dry-run=client -o yaml | apply
for c in "${components[@]}"; do
    "$cli" create secret tls "$RELEASE-$c-tls" --namespace "$NAMESPACE" \
        --cert="$work/$c.crt" --key="$work/$c.key" --dry-run=client -o yaml | apply
done
echo "Saved $RELEASE-ca and the three certificates. They expire: $(openssl x509 -noout -enddate -in "$work/ca.crt" | cut -d= -f2)"

# The MCP server reads its certificate and the authority only when it starts.
if "$cli" get deployment "$RELEASE-mcp" --namespace "$NAMESPACE" >/dev/null 2>&1; then
    "$cli" rollout restart --namespace "$NAMESPACE" \
        "deployment/$RELEASE-api" "deployment/$RELEASE-web" "deployment/$RELEASE-mcp"
fi
