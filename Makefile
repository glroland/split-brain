-include config.mk

VERSION  := $(shell cat VERSION)
ENGINE   ?= podman
REGISTRY ?= registry.example.com
PROJECT  ?= split-brain
CHART    := deploy/helm/split-brain
MODULES  := api web mcp import
# The modules that ship as container images.
IMAGE_MODULES := api web mcp
API_PORT ?= 8443
WEB_PORT ?= 5173
MCP_PORT ?= 8445
export ENGINE API_PORT WEB_PORT MCP_PORT

.PHONY: help install build test lint images push test-images test-keycloak chart-test package release deploy-ocp deploy-k3s dev run-api run-web run-mcp run-keycloak clean check-registry

help:
	@echo "make install      check the tools and fetch the dependencies for building and testing"
	@echo "make run-api      run the API locally over plain HTTP (port $(API_PORT))"
	@echo "make run-web      run the web app locally over plain HTTP (port $(WEB_PORT))"
	@echo "make run-mcp      run the MCP server locally over plain HTTP (port $(MCP_PORT)), against a running API"
	@echo "make run-keycloak run only the throwaway Keycloak (port 8444)"
	@echo "make dev          run the API, web app and MCP server, without Keycloak (KEYCLOAK=1 adds it)"
	@echo "make build        compile every module"
	@echo "make test         lint and test every module and the chart"
	@echo "make images       build the linux/amd64 container images"
	@echo "make test-keycloak  run the API's sign-in checks against a real Keycloak container"
	@echo "make test-images  run the images as OpenShift would and check them"
	@echo "make package      package the Helm chart into dist/"
	@echo "make release      test, push images, package the chart and tag v$(VERSION)"
	@echo "make deploy-ocp   install or upgrade on OpenShift (dev/test), without Argo CD"
	@echo "make deploy-k3s   install or upgrade on k3s (production)"

# Installs nothing on the system: it reports missing tools and fetches the
# project's own dependencies (Cargo crates and npm packages).
install:
	@missing=; for tool in cargo node npm openssl curl helm $(ENGINE); do \
		command -v $$tool >/dev/null || missing="$$missing $$tool"; done; \
		test -z "$$missing" || { echo "Missing tools:$$missing" >&2; exit 1; }
	@cargo fmt --version >/dev/null && cargo clippy --version >/dev/null || { echo "Run: rustup component add rustfmt clippy" >&2; exit 1; }
	cd api && cargo fetch --locked
	cd mcp && cargo fetch --locked
	cd import && cargo fetch --locked
	cd web && npm ci --no-audit --no-fund

build lint:
	@set -e; for module in $(MODULES); do $(MAKE) -C $$module $@; done

# target/ holds the local run's domain data (target/data).
clean:
	@set -e; for module in $(MODULES); do $(MAKE) -C $$module clean; done
	rm -rf target

test: chart-test
	@set -e; for module in $(MODULES); do $(MAKE) -C $$module test; done

images:
	@set -e; for module in $(IMAGE_MODULES); do $(MAKE) -C $$module image; done

test-images: images
	scripts/test-images.sh

chart-test:
	scripts/test-chart.sh

package:
	helm package $(CHART) --version $(VERSION) --app-version $(VERSION) --destination dist

check-registry:
	@test "$(REGISTRY)" != registry.example.com || { echo "Set REGISTRY in config.mk"; exit 1; }

push: check-registry
	@set -e; for module in $(IMAGE_MODULES); do $(MAKE) -C $$module push; done

# The git tag is created last and only locally; push it when you are ready.
release: check-registry
	@test -z "$$(git status --porcelain)" || { echo "Commit your changes first"; exit 1; }
	@! git rev-parse -q --verify refs/tags/v$(VERSION) >/dev/null || { echo "v$(VERSION) already exists; change VERSION"; exit 1; }
	$(MAKE) test test-keycloak test-images
	$(MAKE) push package
	git tag -a v$(VERSION) -m "Split Brain $(VERSION)"

# The image tag comes from the values file unless IMAGE_TAG is given. With the
# Argo CD Application applied, it undoes what this sets; use one or the other.
deploy-ocp:
	@test -n "$(NAMESPACE)" || { echo "Set NAMESPACE in config.mk"; exit 1; }
	helm upgrade --install split-brain $(CHART) --namespace $(NAMESPACE) \
		-f $(CHART)/values-ocp.yaml $(if $(IMAGE_TAG),--set-string image.tag=$(IMAGE_TAG))

deploy-k3s:
	deploy/deploy-k3s.sh

dev:
	scripts/dev.sh

run-api:
	@scripts/run.sh api

run-web:
	@scripts/run.sh web

run-mcp:
	@scripts/run.sh mcp

run-keycloak:
	@scripts/keycloak.sh run

test-keycloak:
	scripts/test-keycloak.sh
