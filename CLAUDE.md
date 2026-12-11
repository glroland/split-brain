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
- The GitHub repository is public. Commit no real hostnames, credentials or
  other details of the environment. Registry host and similar are settings the
  user supplies (`config.mk`, `deploy/values.local.yaml`, both ignored by git);
  committed files use placeholders such as `registry.example.com`.
- The development machine is an Apple silicon Mac and the cluster is x86
  OpenShift: images are always `linux/amd64`.
- Check that tools are installed before relying on them, and ask before
  installing anything.
- Ask before committing, pushing code or images, or deploying to the cluster.

## Commands

- `make dev`: run everything locally
- `make test`: lint and test every module and the chart
- `make test-images`: build the images and run them as OpenShift would
