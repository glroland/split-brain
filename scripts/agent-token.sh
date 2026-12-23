#!/usr/bin/env bash
# Prints an access token for an agent, using its client credentials.
#
#   scripts/agent-token.sh <ocp|k3s> <agent name>
#   scripts/agent-token.sh <ocp|k3s> <agent name> --header
#
# --header prints it as the JSON that Claude Code's headersHelper reads.
#
# The client secret is read from ~/.config/split-brain/<agent name>.secret, or
# the file in SPLIT_BRAIN_AGENT_SECRET_FILE. It is never put on a command line.
# SPLIT_BRAIN_KEYCLOAK_URL and SPLIT_BRAIN_KEYCLOAK_REALM override the values
# file of the cluster.
set -euo pipefail

die() { echo "error: $*" >&2; exit 1; }
for tool in curl jq; do command -v "$tool" >/dev/null 2>&1 || die "$tool is not installed"; done

usage="usage: $0 ocp|k3s <agent name> [--header]"
case ${1:-} in
    ocp | k3s) ;;
    *) die "$usage" ;;
esac
values=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)/deploy/helm/split-brain/values-$1.yaml
agent=${2:-}
[[ $agent =~ ^[a-z0-9][a-z0-9-]*$ ]] || die "$usage"
[[ -z ${3:-} || $3 == --header ]] || die "$usage"

# The value of a key under the keycloak section of the values file.
value() { # key
    awk -v key="$1:" '
        /^[^ #]/ { inside = ($1 == "keycloak:") }
        inside && /^  [^ #]/ && $1 == key { gsub(/"/, "", $2); print $2; exit }
    ' "$values"
}
url=${SPLIT_BRAIN_KEYCLOAK_URL:-$(value url)}
realm=${SPLIT_BRAIN_KEYCLOAK_REALM:-$(value realm)}
[[ $url == https://* ]] || die "the Keycloak URL must start with https://"

file=${SPLIT_BRAIN_AGENT_SECRET_FILE:-$HOME/.config/split-brain/$agent.secret}
[[ -r $file ]] || die "cannot read the client secret from $file"
secret=$(tr -d '\r\n' <"$file")
[[ -n $secret ]] || die "$file is empty"

token=$(
    printf %s "$secret" \
        | curl -sS --fail-with-body --max-time 8 \
            --data-urlencode "grant_type=client_credentials" \
            --data-urlencode "client_id=split-brain-agent-$agent" \
            --data-urlencode "client_secret@-" \
            "${url%/}/realms/$realm/protocol/openid-connect/token" \
        | jq -er .access_token
) || die "Keycloak gave no token for split-brain-agent-$agent"

if [[ ${3:-} == --header ]]; then
    printf %s "$token" | jq -Rc '{Authorization: ("Bearer " + .)}'
else
    printf '%s\n' "$token"
fi
