-include config.mk

VERSION  := $(shell cat VERSION)
ENGINE   ?= podman
REGISTRY ?= registry.example.com
PROJECT  ?= split-brain
CHART    := deploy/helm/split-brain
VALUES   := deploy/values.local.yaml
MODULES  := api web
export ENGINE

.PHONY: help build test lint images push test-images chart-test package release deploy dev clean check-registry

help:
	@echo "make dev          run the API, web app and Keycloak locally"
	@echo "make build        compile every module"
	@echo "make test         lint and test every module and the chart"
	@echo "make images       build the linux/amd64 container images"
	@echo "make test-images  run the images as OpenShift would and check them"
	@echo "make package      package the Helm chart into dist/"
	@echo "make release      test, push images, package the chart and tag v$(VERSION)"
	@echo "make deploy       install or upgrade on OpenShift"

build lint clean:
	@set -e; for module in $(MODULES); do $(MAKE) -C $$module $@; done

test: chart-test
	@set -e; for module in $(MODULES); do $(MAKE) -C $$module test; done

images:
	@set -e; for module in $(MODULES); do $(MAKE) -C $$module image; done

test-images: images
	scripts/test-images.sh

chart-test:
	scripts/test-chart.sh

package:
	helm package $(CHART) --version $(VERSION) --app-version $(VERSION) --destination dist

check-registry:
	@test "$(REGISTRY)" != registry.example.com || { echo "Set REGISTRY in config.mk"; exit 1; }

push: check-registry
	@set -e; for module in $(MODULES); do $(MAKE) -C $$module push; done

# The git tag is created last and only locally; push it when you are ready.
release: check-registry
	@test -z "$$(git status --porcelain)" || { echo "Commit your changes first"; exit 1; }
	@! git rev-parse -q --verify refs/tags/v$(VERSION) >/dev/null || { echo "v$(VERSION) already exists; change VERSION"; exit 1; }
	$(MAKE) test test-images
	$(MAKE) push package
	git tag -a v$(VERSION) -m "Split Brain $(VERSION)"

deploy: check-registry
	@test -n "$(NAMESPACE)" || { echo "Set NAMESPACE in config.mk"; exit 1; }
	@test -f $(VALUES) || { echo "Create $(VALUES) from $(VALUES).example"; exit 1; }
	helm upgrade --install split-brain $(CHART) --namespace $(NAMESPACE) -f $(VALUES) \
		--set image.registry=$(REGISTRY) --set image.repository=$(PROJECT) --set-string image.tag=$(VERSION)

dev:
	scripts/dev.sh
