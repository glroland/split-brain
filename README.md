# Split Brain

A place for notes that you and your AI agents both read and write. See the
[requirements](docs/requirements.md) and [design](docs/design.md). So far the
API has a health check, sign-in through Keycloak, domains, roles, agents and an
audit log. There are no documents yet.

## Run locally

You need Rust (stable, with rustfmt and clippy), Node 22.12 or later, Helm,
curl and openssl. Podman is only needed for images and the optional Keycloak.
`make install` checks for them and fetches the dependencies.

Run each in its own terminal.

```sh
make run-api  # http://localhost:8443/api/v1/health
make run-web  # http://localhost:5173
make run-mcp  # http://localhost:8445/health, MCP at /mcp
```

There is no Keycloak and no login page: the web app opens signed in as
`dev-admin`, a system admin. To be an ordinary user, start it with
`make run-web DEV_USER=dev-user`. The MCP server takes `dev-admin`, `dev-user`
or `dev-agent-<name>` (a registered agent) as its bearer token. This dev sign-in
works only on your own machine. The API's data goes to `target/data`, which
`make clean` removes.

To check real sign-in, run `make run-keycloak` (needs Podman) and add
`KEYCLOAK=1` to `run-api` and `run-web`. The dev realm has the same two users,
with passwords in `.dev/secrets.env`.

These use plain HTTP, for local work only. The web app forwards `/api` to the
API. To use other ports, pass `API_PORT` and `WEB_PORT`, giving `API_PORT` to
both commands. Add `DEV_TLS=1` to either to use HTTPS with a throwaway local
certificate instead. Press Ctrl-C to stop.

The MCP server needs the API running and takes an access token as a bearer
token on every request. Give `MCP_PORT` to change its port.

To run them all together over HTTPS (add `KEYCLOAK=1` for a throwaway Keycloak):

```sh
make dev
```

### Chat

The web app has a chat window that answers questions about a domain's
documents. It is off until you point the API at an OpenAI-compatible model, in
the shell you start it from, and a domain admin turns it on for each domain
(Admin, AI chat), since the text of documents goes to that model:

```sh
export SPLIT_BRAIN_CHAT_BASE_URL=https://models.example.com/v1
export SPLIT_BRAIN_CHAT_MODEL=your-model-name
export SPLIT_BRAIN_CHAT_API_KEY=...   # optional
make run-api
```

The address must be `https://`, except that `http://` is allowed with plain
HTTP `make run-api` (which sets `SPLIT_BRAIN_INSECURE_HTTP=true`), for a model
on this machine. The model has to support tool calling. Use
`SPLIT_BRAIN_CHAT_CA_FILE` if its certificate comes from a private authority.

This serves the web app at <https://localhost:5173>, the API at
<https://localhost:8443/api/v1/health> and the MCP server at
<https://localhost:8445/mcp>. Your browser will warn about the self-signed local
certificate.

## Import from OneNote

`split-brain-import` copies your OneNote notebooks into one domain as
unreviewed documents. It runs on your own machine and only reads from OneNote.
The [design](docs/design.md) says what is and is not brought across.

First, in the web app, make a domain for a trial, register the agent `onenote`
and give it read/write on that domain.

Fetch one section into a folder outside any git repository:

```sh
cargo run --release --manifest-path import/Cargo.toml -- \
    fetch --dir ~/onenote-import --section "My section"
```

It asks for an access token: sign in at
[Graph Explorer](https://developer.microsoft.com/en-us/graph/graph-explorer)
with your Microsoft account, allow `Notes.Read`, and copy the token from the
*Access token* tab. It asks again when the token expires. Allow nothing more
than that, and remove Graph Explorer's access to your account when you are done.

Look through `~/onenote-import` and its `report.md`, then upload. Against
`make run-api`:

```sh
SPLIT_BRAIN_IMPORT_API_URL=http://localhost:8443 SPLIT_BRAIN_INSECURE_HTTP=true \
SPLIT_BRAIN_IMPORT_TOKEN=dev-agent-onenote \
cargo run --release --manifest-path import/Cargo.toml -- \
    upload --dir ~/onenote-import --domain Trial
```

The dev sign-in works only with a debug build of the API, which `make run-api`
is. For a cluster, set `SPLIT_BRAIN_IMPORT_API_URL` to the API's `https://`
address, `SPLIT_BRAIN_KEYCLOAK_URL` and `SPLIT_BRAIN_KEYCLOAK_REALM`, create
the Keycloak client `split-brain-agent-onenote`, and put its secret in
`~/.config/split-brain/onenote.secret`.

The folder holds your notes unencrypted, so delete it when you are done.

## Test

```sh
make test          # lint, unit tests, API tests over TLS, chart checks (needs Helm)
make test-keycloak # sign-in checks against a real Keycloak container
make test-images   # build the amd64 images and run them as OpenShift would
```

## Deploy

| | Development and test | Production |
| --- | --- | --- |
| Cluster | OpenShift | k3s |
| Settings | `deploy/helm/split-brain/values-ocp.yaml` | `deploy/helm/split-brain/values-k3s.yaml` |
| Deployed by | Argo CD, from `main` | `deploy/deploy-k3s.sh`, when you run it |
| Addresses | A Route for each of web, API and MCP | One host under `/split-brain/`, with `/api` and `/mcp` |
| Certificates inside the cluster | OpenShift's service certificates | A private CA from `deploy/create-secrets.sh` |

The values files hold host names and settings, never credentials. To build
images, copy `config.mk.example` to `config.mk`, set your registry, sign in to
it and run `make images push`, or use `deploy/Jenkinsfile`.

### OpenShift

```sh
deploy/create-secrets.sh ocp          # the chat model's key and pull secret
oc apply -f deploy/argo-app.yaml      # Argo CD then follows main
```

To release a build there, set `image.tag` in `values-ocp.yaml` and commit.
Without Argo CD, use `make deploy-ocp`.

### k3s (production)

Needs `kubectl`, `helm` and the `oidc-login` plugin (kubelogin).

```sh
deploy/create-secrets.sh k3s          # certificates, the chat model's key and pull secret
deploy/deploy-k3s.sh
```

To promote a build, set `image.tag` in `values-k3s.yaml` to one that has run on
OpenShift. Run `create-secrets.sh k3s` again before the certificates expire
(two years); it renews them when less than 30 days are left.

Both clusters use one Keycloak realm and the same clients. Run
`deploy/setup-keycloak.sh ocp` and then `deploy/setup-keycloak.sh k3s`: each
adds its web address. It makes the clients in the [design](docs/design.md) and
can give a user the system admin role. Sharing them means a token issued for
dev/test is also accepted by production.

The k3s cluster cannot reach the registry, so `deploy-k3s.sh` first copies the
images to the node: it downloads the tarballs that build archived in Jenkins
(`jenkins.url` and `jenkins.job` in `values-k3s.yaml`) and imports them over SSH
(`deploy/load-images-k3s.sh`). Images already there are not sent again,
`--force` resends them, and `LOAD_IMAGES=0` skips the step.

`deploy/sso-logout.sh` signs everyone out of a realm.

### Agents

1. Run `deploy/setup-keycloak-agents.sh <ocp|k3s>`. It makes the clients
   `split-brain-agent-<name>`, whose tokens last 8 hours, for `claude-code`,
   `golem-dev` and `golem-1` to `golem-10`. Name agents after the environment to set up only
   those.
2. In each cluster, a system admin registers `<name>` under System, Agents, and
   a domain admin grants it read or read-write on the domain's Members screen.
3. The script saves each client secret in `target/secrets/<name>.secret`,
   which git ignores and `make clean` deletes. For an agent on this machine,
   move it to `~/.config/split-brain/<name>.secret`.

Your own agents ask Keycloak for a token with the client credentials grant, send
it as a bearer token, and ask again when it expires.
`scripts/agent-token.sh <ocp|k3s> <name>` prints one.

Claude Code can fetch one each time it connects. Use the full path to the
script, and the address of the MCP server:

```sh
claude mcp add-json --scope user split-brain '{"type":"http",
  "url":"https://split-brain.example.com/mcp",
  "headersHelper":"/path/to/split-brain/scripts/agent-token.sh k3s <name> --header"}'
```

A session open for more than 8 hours has to reconnect (`/mcp`).

To cut an agent off at once, disable it under System, Agents on **both**
clusters. Disabling its client or replacing its secret in Keycloak stops new
tokens, but those already issued work until they expire.

For pulling images, `create-secrets.sh` asks for the path of the registry's pull
secret YAML and saves it as `split-brain-<ocp|k3s>-pull-secret`, which the
values files name. Keep that file outside the repository.

`make release` runs every test, pushes the images, packages the chart into
`dist/` and creates a local git tag for the version in `VERSION`.
