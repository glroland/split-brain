#!/usr/bin/env bash
# Signs every user out of the Keycloak realm Split Brain uses, by ending all of
# the realm's sessions. People pass through Keycloak again on their next
# request; access tokens already issued still work until they expire (at most
# 5 minutes). Needs a Keycloak admin who may manage the realm's users. The
# password is not echoed and is never put on a command line.
#
# Settings may be given as environment variables to skip the questions:
# KEYCLOAK_URL, KEYCLOAK_REALM, KEYCLOAK_ADMIN_REALM, KEYCLOAK_ADMIN_USER.
set -euo pipefail

for tool in curl jq; do
    command -v "$tool" >/dev/null 2>&1 || { echo "$tool is not installed." >&2; exit 1; }
done

url=${KEYCLOAK_URL:-}
if [[ -z $url ]]; then read -r -p "Keycloak URL (e.g. https://keycloak.example.com): " url; fi
url=${url%/}
[[ $url == https://* || $url == http://* ]] || { echo "The URL must start with https:// or http://." >&2; exit 1; }

realm=${KEYCLOAK_REALM:-}
if [[ -z $realm ]]; then read -r -p "Realm to log out [split-brain]: " realm; fi
realm=${realm:-split-brain}

admin_realm=${KEYCLOAK_ADMIN_REALM:-}
if [[ -z $admin_realm ]]; then read -r -p "Realm the admin signs in to [master]: " admin_realm; fi
admin_realm=${admin_realm:-master}

user=${KEYCLOAK_ADMIN_USER:-}
if [[ -z $user ]]; then read -r -p "Admin user: " user; fi
[[ -n $user ]] || { echo "The admin user cannot be empty." >&2; exit 1; }

read -r -s -p "Password for $user: " password
echo
[[ -n $password ]] || { echo "The password cannot be empty." >&2; exit 1; }

read -r -p "End ALL sessions in realm '$realm' at $url? [y/N] " answer
[[ $answer == [yY] || $answer == [yY][eE][sS] ]] || { echo "Cancelled."; exit 0; }

# Credentials go in on stdin (curl --config), not as arguments.
token=$(
    jq -rn --arg u "$user" --arg p "$password" '
        "data-urlencode = \("username=" + $u | @json)\n"
        + "data-urlencode = \("password=" + $p | @json)"' \
        | curl -sS --fail-with-body --config - \
            --data-urlencode "grant_type=password" \
            --data-urlencode "client_id=admin-cli" \
            "$url/realms/$admin_realm/protocol/openid-connect/token" \
        | jq -er .access_token
) || { echo "Could not get an admin token. Check the URL, user and password." >&2; exit 1; }

# The token also stays off the command line.
status=$(
    printf 'header = "Authorization: Bearer %s"\n' "$token" \
        | curl -sS -o /dev/null -w '%{http_code}' --config - \
            -X POST "$url/admin/realms/$realm/logout-all"
)

case $status in
    2??) echo "All sessions in realm '$realm' have been ended." ;;
    401|403) echo "Refused ($status): that admin may not manage realm '$realm'." >&2; exit 1 ;;
    404) echo "Not found (404): check the realm name '$realm'." >&2; exit 1 ;;
    *) echo "Keycloak answered $status." >&2; exit 1 ;;
esac
