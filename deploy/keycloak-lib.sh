# shellcheck shell=bash
# What setup-keycloak.sh and setup-keycloak-agents.sh share. To be sourced.

die() { echo "error: $*" >&2; exit 1; }
for tool in curl jq; do command -v "$tool" >/dev/null 2>&1 || die "$tool is not installed"; done

chart=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/helm/split-brain

# The value of a key one level under a top-level section of the values file.
value() { # section key
    awk -v section="$1:" -v key="$2:" '
        /^[^ #]/ { inside = ($1 == section) }
        inside && /^  [^ #]/ && $1 == key { gsub(/"/, "", $2); print $2; exit }
    ' "$values"
}

# Sets url, realm and values for the environment named, ocp or k3s.
use_environment() { # environment
    case $1 in
        ocp | k3s) values=$chart/values-$1.yaml ;;
        *) die "say which environment: $0 ocp | k3s" ;;
    esac
    # adminUrl, when set, is for a Keycloak whose public address does not serve the
    # admin API; url is what tokens carry.
    url=${KEYCLOAK_URL:-$(value keycloak adminUrl)}
    url=${url:-$(value keycloak url)}
    realm=${KEYCLOAK_REALM:-$(value keycloak realm)}
    url=${url%/}
    [[ $url == https://* || $url == http://* ]] || die "the Keycloak URL must start with https:// or http://"
    [[ $realm =~ ^[A-Za-z0-9._-]+$ ]] || die "not a realm name: $realm"
}

ask() { # variable question default
    local answer=${!1:-}
    if [[ -z $answer ]]; then read -r -p "$2${3:+ [$3]}: " answer; fi
    printf -v "$1" '%s' "${answer:-$3}"
}

# Asks who the Keycloak admin is, then for their password.
ask_admin() {
    ask KEYCLOAK_ADMIN_REALM "Realm the admin signs in to" master
    ask KEYCLOAK_ADMIN_USER "Admin user" ""
    [[ -n $KEYCLOAK_ADMIN_USER ]] || die "the admin user cannot be empty"
    read -r -s -p "Password for $KEYCLOAK_ADMIN_USER: " password
    echo
    [[ -n $password ]] || die "the password cannot be empty"
}

# Signs in with the password ask_admin took, and sets up $work for call.
sign_in() {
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
}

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

# No browser sign-in and no password grant.
# shellcheck disable=SC2034
off='"standardFlowEnabled": false, "implicitFlowEnabled": false, "directAccessGrantsEnabled": false'
