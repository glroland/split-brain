#!/usr/bin/env bash
# Creates or corrects the Keycloak clients of split-brain's agents. Safe to run
# again: a client that is there keeps its secret.
#
#   deploy/setup-keycloak-agents.sh ocp|k3s            claude-code, golem-dev and golem-1 to golem-10
#   deploy/setup-keycloak-agents.sh ocp|k3s <name>...  only the agents named
#
# Each agent gets the client split-brain-agent-<name>: its own credentials only,
# with tokens that last 8 hours. Both clusters use one realm, so one run serves
# both. Run setup-keycloak.sh first; the realm and split-brain-api must be there.
#
# Needs a Keycloak admin who may manage the realm. The password is not echoed,
# and neither it nor the token is put on a command line. Client secrets are not
# shown: copy them from the admin console.
#
# Settings may be given as environment variables to skip questions:
# KEYCLOAK_URL, KEYCLOAK_REALM, KEYCLOAK_ADMIN_REALM, KEYCLOAK_ADMIN_USER.
set -euo pipefail

# shellcheck source=deploy/keycloak-lib.sh
. "$(dirname "${BASH_SOURCE[0]}")/keycloak-lib.sh"
use_environment "${1:-}"
shift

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

for agent in "${agents[@]}"; do
    client "split-brain-agent-$agent" "{$off, \"publicClient\": false, \"serviceAccountsEnabled\": true,
        \"fullScopeAllowed\": false, \"attributes\": {\"access.token.lifespan\": \"28800\"}}"
    audience "$(client_id "split-brain-agent-$agent")"
done

echo
echo "Done. For each agent: copy its secret from the client's Credentials tab,"
echo "then register it in split-brain (System, Agents) on each cluster."
