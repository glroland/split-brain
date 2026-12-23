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
#   split-brain-agent-<name>   one for each agent you name (optional)
# and, if you name a user, gives them the system admin role. It creates no
# groups: domain roles are granted inside split-brain, by email address.
#
# Needs a Keycloak admin who may manage the realm (and create it, if it is not
# there). The password is not echoed, and neither it nor the token is put on a
# command line. Client secrets are not shown: copy them from the admin console.
#
# Settings may be given as environment variables to skip questions:
# KEYCLOAK_URL, KEYCLOAK_REALM, KEYCLOAK_ADMIN_REALM, KEYCLOAK_ADMIN_USER,
# WEB_URL (the web app's address), SYSTEM_ADMIN (a user name or email),
# AGENTS (names separated by spaces).
set -euo pipefail

die() { echo "error: $*" >&2; exit 1; }
for tool in curl jq; do command -v "$tool" >/dev/null 2>&1 || die "$tool is not installed"; done

chart=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/helm/split-brain
case ${1:-} in
    ocp | k3s) values=$chart/values-$1.yaml ;;
    *) die "say which environment: $0 ocp | k3s" ;;
esac

# The value of a key one level under a top-level section of the values file.
value() { # section key
    awk -v section="$1:" -v key="$2:" '
        /^[^ #]/ { inside = ($1 == section) }
        inside && /^  [^ #]/ && $1 == key { gsub(/"/, "", $2); print $2; exit }
    ' "$values"
}

# The scheme, host and port of an address.
# shellcheck disable=SC2001
origin_of() { sed 's|^\([a-z]*://[^/]*\).*|\1|' <<<"$1"; }

# adminUrl, when set, is for a Keycloak whose public address does not serve the
# admin API; url is what tokens carry.
url=${KEYCLOAK_URL:-$(value keycloak adminUrl)}
url=${url:-$(value keycloak url)}
realm=${KEYCLOAK_REALM:-$(value keycloak realm)}
url=${url%/}
[[ $url == https://* || $url == http://* ]] || die "the Keycloak URL must start with https:// or http://"
[[ $realm =~ ^[A-Za-z0-9._-]+$ ]] || die "not a realm name: $realm"

# The web app's address: its own Route on OpenShift. On k3s, ingress.url; with
# none, the edge proxy is taken to serve it beside Keycloak, under the base path.
suffix=$(value route hostSuffix)
if [[ -n $suffix ]]; then
    default_web=https://split-brain-web$suffix
else
    default_web=$(value ingress url)
    default_web=${default_web:-$(origin_of "$url")$(value ingress basePath)}
fi

ask() { # variable question default
    local answer=${!1:-}
    if [[ -z $answer ]]; then read -r -p "$2${3:+ [$3]}: " answer; fi
    printf -v "$1" '%s' "${answer:-$3}"
}

echo "Keycloak: $url"
echo "Realm:    $realm"
ask WEB_URL "Web app address" "$default_web"
web=${WEB_URL%/}
[[ $web =~ ^https?://[A-Za-z0-9._:/-]+$ ]] || die "not a web address: $web"
origin=$(origin_of "$web")
ask SYSTEM_ADMIN "User to make system admin, by user name or email (blank to skip)" ""
ask AGENTS "Agent names, separated by spaces (blank for none)" ""
read -r -a agents <<<"${AGENTS:-}"
for agent in ${agents[@]+"${agents[@]}"}; do
    [[ $agent =~ ^[a-z0-9][a-z0-9-]*$ ]] || die "agent names are lower case letters, digits and -: $agent"
done
ask KEYCLOAK_ADMIN_REALM "Realm the admin signs in to" master
ask KEYCLOAK_ADMIN_USER "Admin user" ""
[[ -n $KEYCLOAK_ADMIN_USER ]] || die "the admin user cannot be empty"
read -r -s -p "Password for $KEYCLOAK_ADMIN_USER: " password
echo
[[ -n $password ]] || die "the password cannot be empty"
read -r -p "Set up split-brain in realm '$realm' at $url? [y/N] " answer
[[ $answer == [yY] || $answer == [yY][eE][sS] ]] || { echo "Cancelled."; exit 0; }

umask 077
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

# Credentials go in on stdin (curl --config), not as arguments.
token=$(
    jq -rn --arg u "$KEYCLOAK_ADMIN_USER" --arg p "$password" '
        "data-urlencode = \("username=" + $u | @json)\n"
        + "data-urlencode = \("password=" + $p | @json)"' \
        | curl -sS --fail-with-body --config - \
            --data-urlencode "grant_type=password" \
            --data-urlencode "client_id=admin-cli" \
            "$url/realms/$KEYCLOAK_ADMIN_REALM/protocol/openid-connect/token" \
        | jq -er .access_token
) || die "could not get an admin token; check the URL, user and password"
unset password
printf 'Authorization: Bearer %s\n' "$token" >"$work/auth"
unset token

# Calls the admin API. Leaves the status in $status and the answer in $work/out.
call() { # method path [json]
    local body=()
    if [[ $# -gt 2 ]]; then
        printf %s "$3" >"$work/in"
        body=(-H "Content-Type: application/json" --data-binary "@$work/in")
    fi
    status=$(curl -sS -o "$work/out" -w '%{http_code}' -X "$1" -H "@$work/auth" \
        ${body[@]+"${body[@]}"} "$url/admin/$2") || die "cannot reach $url"
}
must() { # method path [json]
    call "$@"
    [[ $status == 2?? ]] || die "$1 $2 answered $status: $(cat "$work/out")"
}

call GET "realms/$realm"
if [[ $status == 404 ]]; then
    read -r -p "Realm '$realm' does not exist. Create it? [y/N] " answer
    [[ $answer == [yY] || $answer == [yY][eE][sS] ]] || die "nothing was changed"
    must POST realms "$(jq -n --arg r "$realm" '{realm: $r, enabled: true}')"
    echo "Created realm $realm. A new token is needed to manage it: run this again."
    exit 0
fi
[[ $status == 200 ]] || die "cannot read realm '$realm' ($status)"

client_id() { # clientId -> Keycloak's own ID, or nothing
    must GET "realms/$realm/clients?clientId=$1"
    jq -r '.[0].id // empty' "$work/out"
}

# Creates the client, or applies the settings over the one that is there.
client() { # clientId settings
    local id merged
    id=$(client_id "$1")
    if [[ -z $id ]]; then
        must POST "realms/$realm/clients" "$(jq --arg c "$1" '. + {clientId: $c, enabled: true}' <<<"$2")"
        echo "Created client $1"
    else
        must GET "realms/$realm/clients/$id"
        merged=$(jq --argjson new "$2" '
            . as $old
            | . * $new
            | if $new.redirectUris then .redirectUris = (($old.redirectUris // []) + $new.redirectUris | unique) else . end
            | if $new.webOrigins then .webOrigins = (($old.webOrigins // []) + $new.webOrigins | unique) else . end
            | ($old.attributes["post.logout.redirect.uris"] // "") as $before
            | if $new.attributes["post.logout.redirect.uris"] then
                .attributes["post.logout.redirect.uris"] =
                  (($before / "##") + [$new.attributes["post.logout.redirect.uris"]] | map(select(. != "")) | unique | join("##"))
              else . end' "$work/out")
        must PUT "realms/$realm/clients/$id" "$merged"
        echo "Updated client $1"
    fi
}

# Puts split-brain-api in the audience of the client's access tokens.
audience() { # Keycloak's client ID
    must GET "realms/$realm/clients/$1/protocol-mappers/models"
    jq -e 'any(.[]; .protocolMapper == "oidc-audience-mapper"
        and .config["included.client.audience"] == "split-brain-api"
        and .config["access.token.claim"] == "true")' "$work/out" >/dev/null && return 0
    must POST "realms/$realm/clients/$1/protocol-mappers/models" '{
        "name": "split-brain-api audience", "protocol": "openid-connect",
        "protocolMapper": "oidc-audience-mapper",
        "config": {"included.client.audience": "split-brain-api",
                   "access.token.claim": "true", "id.token.claim": "false"}}'
}

off='"standardFlowEnabled": false, "implicitFlowEnabled": false, "directAccessGrantsEnabled": false'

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

for agent in ${agents[@]+"${agents[@]}"}; do
    client "split-brain-agent-$agent" "{$off, \"publicClient\": false, \"serviceAccountsEnabled\": true,
        \"fullScopeAllowed\": false, \"attributes\": {\"access.token.lifespan\": \"28800\"}}"
    audience "$(client_id "split-brain-agent-$agent")"
done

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
if [[ ${#agents[@]} -gt 0 ]]; then
    echo "Copy each agent's secret from its Credentials tab, then register the agent in split-brain (System, Agents)."
fi
