#!/usr/bin/env bash
# Sets up what split-brain needs in a Keycloak realm. Safe to run again: it
# adds what is missing and corrects split-brain's own clients, keeping any
# other redirect URIs and web origins they have.
#
#   deploy/setup-keycloak.sh ocp   dev/test, from values-ocp.yaml
#   deploy/setup-keycloak.sh k3s   production, from values-k3s.yaml
#
# It makes:
#   split-brain-api    the tokens' audience, with the client role
#                      split-brain-system-admin
#   split-brain-web    public sign-in with PKCE for the web app
# and, if you name a user, gives them the system admin role. Agents' clients
# are made by setup-keycloak-agents.sh. It creates no
# groups: domain roles are granted inside split-brain, by email address.
#
# Needs a Keycloak admin who may manage the realm (and create it, if it is not
# there). The password is not echoed, and neither it nor the token is put on a
# command line.
#
# Settings may be given as environment variables to skip questions:
# KEYCLOAK_URL, KEYCLOAK_REALM, KEYCLOAK_ADMIN_REALM, KEYCLOAK_ADMIN_USER,
# WEB_URL (the web app's address), SYSTEM_ADMIN (a user name or email).
set -euo pipefail

# shellcheck source=deploy/keycloak-lib.sh
. "$(dirname "${BASH_SOURCE[0]}")/keycloak-lib.sh"
use_environment "${1:-}"

# The scheme, host and port of an address.
# shellcheck disable=SC2001
origin_of() { sed 's|^\([a-z]*://[^/]*\).*|\1|' <<<"$1"; }

# The web app's address: its own Route on OpenShift. On k3s, ingress.url; with
# none, the edge proxy is taken to serve it beside Keycloak, under the base path.
suffix=$(value route hostSuffix)
if [[ -n $suffix ]]; then
    default_web=https://split-brain-web$suffix
else
    default_web=$(value ingress url)
    default_web=${default_web:-$(origin_of "$url")$(value ingress basePath)}
fi

echo "Keycloak: $url"
echo "Realm:    $realm"
ask WEB_URL "Web app address" "$default_web"
web=${WEB_URL%/}
[[ $web =~ ^https?://[A-Za-z0-9._:/-]+$ ]] || die "not a web address: $web"
origin=$(origin_of "$web")
ask SYSTEM_ADMIN "User to make system admin, by user name or email (blank to skip)" ""
ask_admin
read -r -p "Set up split-brain in realm '$realm' at $url? [y/N] " answer
[[ $answer == [yY] || $answer == [yY][eE][sS] ]] || { echo "Cancelled."; exit 0; }

sign_in

call GET "realms/$realm"
if [[ $status == 404 ]]; then
    read -r -p "Realm '$realm' does not exist. Create it? [y/N] " answer
    [[ $answer == [yY] || $answer == [yY][eE][sS] ]] || die "nothing was changed"
    must POST realms "$(jq -n --arg r "$realm" '{realm: $r, enabled: true}')"
    echo "Created realm $realm. A new token is needed to manage it: run this again."
    exit 0
fi
[[ $status == 200 ]] || die "cannot read realm '$realm' ($status)"

client split-brain-api "{$off, \"publicClient\": false, \"serviceAccountsEnabled\": false}"
api=$(client_id split-brain-api)

call GET "realms/$realm/clients/$api/roles/split-brain-system-admin"
if [[ $status == 404 ]]; then
    must POST "realms/$realm/clients/$api/roles" \
        '{"name": "split-brain-system-admin", "description": "Creates, renames and archives domains, and registers agents"}'
    must GET "realms/$realm/clients/$api/roles/split-brain-system-admin"
    echo "Created role split-brain-system-admin"
elif [[ $status != 200 ]]; then
    die "cannot read the system admin role ($status)"
fi
role=$(cat "$work/out")

# The API refuses a person's token that lives longer than 300 seconds, and an
# agent's own that lives longer than 8 hours. Tokens carry only the roles each
# client is allowed, not everything the user holds in the realm.
client split-brain-web "$(jq -n --arg url "$web/" --arg origin "$origin" '{
    publicClient: true, standardFlowEnabled: true, implicitFlowEnabled: false,
    directAccessGrantsEnabled: false, serviceAccountsEnabled: false, fullScopeAllowed: false,
    redirectUris: [$url], webOrigins: [$origin],
    attributes: {"pkce.code.challenge.method": "S256", "access.token.lifespan": "300",
                 "post.logout.redirect.uris": $url}}')"
web_id=$(client_id split-brain-web)
audience "$web_id"
# Without this the role would be left out of the web app's tokens.
must POST "realms/$realm/clients/$web_id/scope-mappings/clients/$api" "[$role]"

if [[ -n $SYSTEM_ADMIN ]]; then
    field=username
    [[ $SYSTEM_ADMIN != *@* ]] || field=email
    must GET "realms/$realm/users?exact=true&$field=$(jq -rn --arg v "$SYSTEM_ADMIN" '$v | @uri')"
    user=$(jq -c 'if length == 1 then .[0] else empty end' "$work/out")
    [[ -n $user ]] || die "no single user with $field '$SYSTEM_ADMIN'; the clients are set up, the role is not given"
    user_id=$(jq -r .id <<<"$user")
    must POST "realms/$realm/users/$user_id/role-mappings/clients/$api" "[$role]"
    echo "Gave $SYSTEM_ADMIN the system admin role"
    if [[ $(jq -r .emailVerified <<<"$user") != true ]]; then
        echo "warning: that user's email is not marked verified, so domain roles granted to it will not apply." >&2
    fi
fi

echo
echo "Done. The web app may sign in from $web/"
echo "Agents are set up separately: deploy/setup-keycloak-agents.sh"
