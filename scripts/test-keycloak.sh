#!/usr/bin/env bash
# Runs the API's sign-in checks against a real throwaway Keycloak container,
# to prove that real tokens pass the issuer, audience and role checks.
set -euo pipefail
cd "$(dirname "$0")/.."
root=$PWD
engine=${ENGINE:-podman}
name=split-brain-test-keycloak
port=${TEST_KEYCLOAK_PORT:-8445}

cleanup() { "$root/scripts/keycloak.sh" stop "$name"; }
trap cleanup EXIT
cleanup

scripts/keycloak.sh start "$name" "$port"
scripts/keycloak.sh wait "$port"

# shellcheck disable=SC1091
source .dev/secrets.env
cd api
SPLIT_BRAIN_TEST_KEYCLOAK_URL=https://localhost:$port/realms/split-brain \
    SPLIT_BRAIN_TEST_KEYCLOAK_CA_FILE=$PWD/../.dev/tls/tls.crt \
    SPLIT_BRAIN_TEST_ADMIN_PASSWORD=$DEV_ADMIN_PASSWORD \
    SPLIT_BRAIN_TEST_USER_PASSWORD=$DEV_USER_PASSWORD \
    SPLIT_BRAIN_TEST_AGENT_SECRET=$DEV_AGENT_TEST_SECRET \
    cargo test --locked --test keycloak -- --ignored --test-threads=1
