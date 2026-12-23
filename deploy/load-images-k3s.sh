#!/usr/bin/env bash
# Puts the api, web and mcp images into the k3s node's containerd store, for a
# node that cannot reach the image registry. The chart's pullPolicy is
# IfNotPresent, so pods then start without a pull. deploy-k3s.sh runs this.
#
# The images are the tarballs the Jenkins build archives (deploy/Jenkinsfile),
# and image.tag is the build number. They are streamed from Jenkins to the node
# over SSH (no container engine or local copy needed) and imported with
# `sudo k3s ctr`. An image the node already has under this tag is not sent
# again; with all three there, Jenkins is not contacted at all.
#
# Prompts, all before the downloads: the SSH password, the sudo password and,
# if anything is missing, the Jenkins user name and password.
#
# --force (or FORCE=1) sends all three anyway, and removes the node's copy under
# this tag before importing the new one.
#
# Optional environment:
#   NODE_SSH      ssh target of the k3s node (default: evolved)
#   IMAGE_TAG     build number to load (default: image.tag in values-k3s.yaml)
#   JENKINS_URL   default: jenkins.url in values-k3s.yaml
#   JENKINS_JOB   "folder/job" for a folder (default: jenkins.job there)
#   JENKINS_USER  asked if unset (the password is only ever read from the prompt)
# Jenkins keeps the artifacts of the last 3 builds only.
set -euo pipefail

for arg in "$@"; do
    case $arg in
        --force) FORCE=1 ;;
        *) echo "usage: $0 [--force]" >&2; exit 2 ;;
    esac
done

script_dir=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
chart=$script_dir/helm/split-brain
NODE_SSH=${NODE_SSH:-evolved}
components="api web mcp"

# The value of a key one level under a top-level section of a values file.
value() { # file section key
    awk -v section="$2:" -v key="$3:" '
        /^[^ #]/ { inside = ($1 == section) }
        inside && /^  [^ #]/ && $1 == key {
            sub(/^ *[^ ]+ */, ""); sub(/ +#.*/, ""); sub(/ +$/, ""); gsub(/"/, ""); print; exit }
    ' "$1"
}
setting() { # section key -> values-k3s.yaml, else values.yaml
    local found
    found=$(value "$chart/values-k3s.yaml" "$1" "$2")
    echo "${found:-$(value "$chart/values.yaml" "$1" "$2")}"
}

registry=$(setting image registry)
repository=$(setting image repository)
tag=${IMAGE_TAG:-$(setting image tag)}
[[ -n $registry && -n $repository && -n $tag ]] ||
    { echo "error: cannot read image.registry, repository and tag from the values files" >&2; exit 1; }
# They go into a command run as root on the node.
[[ $registry$repository$tag =~ ^[A-Za-z0-9._:/-]+$ ]] ||
    { echo "error: the image registry, repository or tag holds an unexpected character" >&2; exit 1; }
ref() { echo "$registry/$repository/$1:$tag"; }

ask() { # variable prompt [silent]
    local answer
    if [[ ${3:-} == silent ]]; then
        read -r -s -p "$2: " answer </dev/tty
        echo >&2
    else
        read -r -p "$2: " answer </dev/tty
    fi
    printf -v "$1" '%s' "$answer"
}

# One SSH connection (password asked once) shared by every ssh below.
ctl_dir=$(mktemp -d)
ssh_opts=(-o ControlMaster=auto -o "ControlPath=$ctl_dir/c" -o ControlPersist=yes)
remote_dir=
node() { ssh "${ssh_opts[@]}" "$NODE_SSH" "$@"; }
cleanup() {
    [[ -z $remote_dir ]] || node "rm -rf '$remote_dir'" 2>/dev/null || true
    ssh "${ssh_opts[@]}" -O exit "$NODE_SSH" 2>/dev/null || true
    rm -rf "$ctl_dir"
}
trap cleanup EXIT
trap 'echo "error: load-images-k3s.sh stopped at line $LINENO (exit $?)" >&2' ERR

echo "Connecting to $NODE_SSH (enter the SSH password if asked)..."
remote_dir=$(node 'mktemp -d')

# Asked now, not after the downloads, where a waiting prompt would time out.
# It goes to `sudo -S` on stdin, never on a command line.
ask sudo_password "sudo password on $NODE_SSH" silent
as_root() { printf '%s\n' "$sudo_password" | node "sudo -S -p '' $1"; }
as_root true || { echo "error: sudo on $NODE_SSH rejected that password" >&2; exit 1; }

present=$(as_root "k3s ctr -n k8s.io images ls -q" | tr -d '\r')
missing=
for component in $components; do
    if [[ ${FORCE:-0} != 1 ]] && grep -qxF "$(ref "$component")" <<<"$present"; then
        echo "$(ref "$component") is already in k3s, skipping."
    else
        missing="$missing $component"
    fi
done
[[ -n $missing ]] || exit 0

jenkins_url=${JENKINS_URL:-$(setting jenkins url)}
jenkins_url=${jenkins_url%/}
job=${JENKINS_JOB:-$(setting jenkins job)}
[[ -n $jenkins_url && -n $job ]] ||
    { echo "error: set jenkins.url and jenkins.job in values-k3s.yaml" >&2; exit 1; }
[[ -n ${JENKINS_USER:-} ]] || ask JENKINS_USER "Jenkins user name"
ask jenkins_password "Jenkins password (or API token) for $JENKINS_USER" silent

build_url=$jenkins_url
IFS=/ read -r -a job_parts <<<"$job"
for part in "${job_parts[@]}"; do build_url+=/job/${part// /%20}; done
build_url+=/$tag

# The credentials go in on stdin (curl --config), not in the process list.
jenkins_curl() {
    local escaped
    escaped=$(printf '%s:%s' "$JENKINS_USER" "$jenkins_password" | sed 's/\\/\\\\/g; s/"/\\"/g')
    printf 'user = "%s"\n' "$escaped" | curl --fail --show-error --location -K - "$@"
}

echo "Checking Jenkins build $tag..."
jenkins_curl --silent --output /dev/null "$build_url/api/json" || {
    echo "error: cannot read $build_url (wrong address, job or password, or build $tag was discarded)" >&2
    exit 1
}

for component in $missing; do
    echo "$component: Jenkins build $tag -> $NODE_SSH..."
    jenkins_curl --progress-bar "$build_url/artifact/split-brain-$component-dockerimage.tar" |
        node "cat > '$remote_dir/$component.tar'"
    node "test -s '$remote_dir/$component.tar'" ||
        { echo "error: the $component tarball is empty" >&2; exit 1; }
done

# The import runs as root, base64-encoded so no quoting layer can mangle it.
# ctr shows no progress, so an elapsed-time line ticks meanwhile.
for component in $missing; do
    remote_script='set -e
if [ FORCEVALUE = 1 ]; then
    k3s ctr -n k8s.io images rm "REF" >/dev/null 2>&1 || true
fi
start=$(date +%s)
k3s ctr -n k8s.io images import "FILE" >/dev/null &
pid=$!
while kill -0 "$pid" 2>/dev/null; do
    printf "\r  ...%ss elapsed" "$(( $(date +%s) - start ))"
    sleep 2
done
wait "$pid"
echo
k3s ctr -n k8s.io images ls -q | grep -qxF "REF" || {
    echo "REF is not there after the import; is the Jenkins REGISTRY the same as image.registry?" >&2
    exit 1
}'
    remote_script=${remote_script//FORCEVALUE/${FORCE:-0}}
    remote_script=${remote_script//REF/$(ref "$component")}
    remote_script=${remote_script//FILE/$remote_dir/$component.tar}
    script_b64=$(printf '%s' "$remote_script" | base64 | tr -d '\n')
    echo "$component: importing into k3s..."
    as_root "sh -c \"\$(echo $script_b64 | base64 -d)\""
done
echo "Images $tag are on $NODE_SSH."
