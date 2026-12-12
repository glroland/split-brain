# Split Brain

A place for notes that you and your AI agents both read and write. See the
[requirements](docs/requirements.md) and [design](docs/design.md). So far the
API has a health check, sign-in through Keycloak, domains, roles, agents and an
audit log. There are no documents yet.

## Run locally

You need Rust (stable, with rustfmt and clippy), Node 22.12 or later, Podman,
Helm, curl and openssl. `make install` checks for them and fetches the
dependencies.

Run each in its own terminal.

```sh
make run-keycloak  # the throwaway Keycloak, https://localhost:8444
make run-api       # http://localhost:8443/api/v1/health
make run-web       # http://localhost:5173
make run-mcp       # http://localhost:8445/health, MCP at /mcp
```

The API starts without Keycloak, but only the health check works until it is
up. Its data goes to `target/data`, which `make clean` removes. The dev realm has two users, `dev-admin` (a
system admin) and `dev-user`, with passwords in `.dev/secrets.env`.

These use plain HTTP, for local work only. The web app forwards `/api` to the
API. To use other ports, pass `API_PORT` and `WEB_PORT`, giving `API_PORT` to
both commands. Add `DEV_TLS=1` to either to use HTTPS with a throwaway local
certificate instead. Press Ctrl-C to stop.

The MCP server needs the API running and takes an access token as a bearer
token on every request. Give `MCP_PORT` to change its port.

To run them all together over HTTPS, with a throwaway Keycloak:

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
<https://localhost:8443/api/v1/health>, the MCP server at
<https://localhost:8445/mcp> and a throwaway Keycloak at
<https://localhost:8444>. Your browser will warn about the self-signed local
certificate.

## Test

```sh
make test          # lint, unit tests, API tests over TLS, chart checks (needs Helm)
make test-keycloak # sign-in checks against a real Keycloak container
make test-images   # build the amd64 images and run them as OpenShift would
```

## Deploy to OpenShift

1. Copy `config.mk.example` to `config.mk` and set your registry, project and
   namespace.
2. Copy `deploy/values.local.yaml.example` to `deploy/values.local.yaml` and set
   the host name.
3. Sign in with `podman login <registry>` and `oc login`.
4. `make images push`, then `make deploy`.

If the registry needs credentials to pull, create a pull secret in the
namespace and name it under `image.pullSecrets` in your values file.

`make release` runs every test, pushes the images, packages the chart into
`dist/` and creates a local git tag for the version in `VERSION`.
