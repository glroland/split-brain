#!/usr/bin/env bash
# Creates or corrects the Keycloak clients of split-brain's agents. Safe to run
# again: a client that is there keeps its secret.
#
#   deploy/setup-keycloak-agents.sh [ocp|k3s]            claude-code, golem-dev and golem-1 to golem-10
#   deploy/setup-keycloak-agents.sh [ocp|k3s] <name>...  only the agents named
#
# Each agent gets the client split-brain-agent-<name>: its own credentials only,
# with tokens that last 8 hours. Both clusters use one realm, so one run serves
# both; ocp or k3s only picks the values file the realm is read from (default:
# k3s). Run setup-keycloak.sh first; the realm and split-brain-api must be there.
#
# Needs a Keycloak admin who may manage the realm. The password is not echoed,
# and neither it nor the token is put on a command line.
#
# Each client's secret is saved, not shown, in target/secrets/<name>.secret,
# readable only by you. git ignores target/ and `make clean` deletes it, so
# move the secrets to where they are kept.
#
# Settings may be given as environment variables to skip questions:
# KEYCLOAK_URL, KEYCLOAK_REALM, KEYCLOAK_ADMIN_REALM, KEYCLOAK_ADMIN_USER.
set -euo pipefail

# shellcheck source=deploy/keycloak-lib.sh
. "$(dirname "${BASH_SOURCE[0]}")/keycloak-lib.sh"
environment=k3s
if [[ ${1:-} == ocp || ${1:-} == k3s ]]; then
    environment=$1
    shift
fi
use_environment "$environment"

agents=("$@")
[[ ${#agents[@]} -gt 0 ]] || agents=(claude-code golem-dev golem-{1..10})
for agent in "${agents[@]}"; do
    [[ $agent =~ ^[a-z0-9]+(-[a-z0-9]+)*$ && ${#agent} -le 40 ]] \
        || die "an agent name is lower case letters and digits, joined by single hyphens, up to 40 characters: $agent"
done

echo "Keycloak: $url"
echo "Realm:    $realm"
echo "Agents:   ${agents[*]}"
ask_admin
read -r -p "Set up these agents in realm '$realm' at $url? [y/N] " answer
[[ $answer == [yY] || $answer == [yY][eE][sS] ]] || { echo "Cancelled."; exit 0; }
sign_in

[[ -n $(client_id split-brain-api) ]] || die "there is no split-brain-api client; run setup-keycloak.sh first"

secrets=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)/target/secrets
mkdir -p "$secrets"
chmod 700 "$secrets"

for agent in "${agents[@]}"; do
    client "split-brain-agent-$agent" "{$off, \"publicClient\": false, \"serviceAccountsEnabled\": true,
        \"fullScopeAllowed\": false, \"attributes\": {\"access.token.lifespan\": \"28800\"}}"
    id=$(client_id "split-brain-agent-$agent")
    audience "$id"
    must GET "realms/$realm/clients/$id/client-secret"
    secret=$(jq -er '.value | select(. != "")' "$work/out") \
        || die "Keycloak gave no secret for split-brain-agent-$agent"
    # umask is 077 since sign_in; chmod corrects a file that was already there.
    printf '%s\n' "$secret" >"$secrets/$agent.secret"
    chmod 600 "$secrets/$agent.secret"
done
unset secret

echo
echo "Done. The secrets are in $secrets"
echo "Register each agent in split-brain (System, Agents) on each cluster."
