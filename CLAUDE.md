# Split Brain

Read [docs/requirements.md](docs/requirements.md) and
[docs/design.md](docs/design.md) first. They are the agreed requirements and
design.

## Standing rules

- If you find a gap in the docs or want to change a decision, say so before
  building around it. Keep the docs in step with what is agreed.
- Build only the current step of "Build order" in the design. No empty modules
  to fill out the layout.
- Prefix names with `split-brain`. Never use "kb" or "knowledge base" in names.
- The GitHub repository is public. Commit no credentials, keys or tokens: those
  live in cluster Secrets (`deploy/create-secrets.sh`). Real hostnames are
  allowed in the two cluster values files (`values-ocp.yaml`,
  `values-k3s.yaml`); elsewhere use placeholders such as
  `registry.example.com`.
- OpenShift is dev/test (Argo CD, `deploy/argo-app.yaml`); k3s is production
  (`deploy/deploy-k3s.sh`). Keep the chart working on both, and keep each
  cluster's security settings at least as strict as they are.
- The development machine is an Apple silicon Mac and the clusters are x86
  (OpenShift and k3s): images are always `linux/amd64`.
- Check that tools are installed before relying on them, and ask before
  installing anything.
- The current focus is local testing. Leave container builds and Kubernetes
  work until the user asks for it.
- Ask before committing, pushing code or images, or deploying to the cluster.

## Server security policy (required)

`home-utils/evolved/SECURITY.md` (a private repository checked out beside this
one) governs access to the production cluster. Read it before changing
deployment, ingress, auth or network settings; warn and stop rather than break
it. Split Brain is internal only: publishing it needs the owner's approval.

## Commands

- `make run-api`, `make run-web`: run one service locally over plain HTTP (ports 8443 and 5173)
- `make dev`: run both over HTTPS, plus a throwaway Keycloak
- `make test`: lint and test every module and the chart
- `make test-images`: build the images and run them as OpenShift would
- `make deploy-ocp`, `make deploy-k3s`: deploy to dev/test or production
