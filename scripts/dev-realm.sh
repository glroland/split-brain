#!/usr/bin/env bash
# Writes the dev realm for the throwaway Keycloak to .dev/realm/, with
# passwords and the test agent's secret generated on first use. Nothing
# generated here is committed.
set -euo pipefail
cd "$(dirname "$0")/.."

mkdir -p .dev/realm
chmod 700 .dev
if [[ ! -f .dev/secrets.env ]]; then
    (umask 077 && printf 'DEV_ADMIN_PASSWORD=%s\nDEV_USER_PASSWORD=%s\nDEV_AGENT_TEST_SECRET=%s\n' \
        "$(openssl rand -hex 16)" "$(openssl rand -hex 16)" "$(openssl rand -hex 16)" >.dev/secrets.env)
fi
# shellcheck disable=SC1091
source .dev/secrets.env

# Hex digits only, so the values are safe in sed.
(umask 077 && sed \
    -e "s/__ADMIN_PASSWORD__/$DEV_ADMIN_PASSWORD/" \
    -e "s/__USER_PASSWORD__/$DEV_USER_PASSWORD/" \
    -e "s/__AGENT_TEST_SECRET__/$DEV_AGENT_TEST_SECRET/g" \
    deploy/dev/split-brain-realm.json >.dev/realm/split-brain-realm.json)
chmod 644 .dev/realm/split-brain-realm.json
chmod 755 .dev/realm
