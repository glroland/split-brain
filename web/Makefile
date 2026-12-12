-include ../config.mk

VERSION  := $(shell cat ../VERSION)
ENGINE   ?= podman
REGISTRY ?= registry.example.com
PROJECT  ?= split-brain
IMAGE    := web
TAG      ?= $(VERSION)
REF      := $(REGISTRY)/$(PROJECT)/$(IMAGE):$(TAG)

.PHONY: build test lint image push release clean

node_modules: package.json package-lock.json
	npm ci --no-audit --no-fund
	@touch node_modules

build: node_modules
	npm run build

lint: node_modules
	npx tsc --noEmit

test: lint
	npm test

image:
	$(ENGINE) build --platform linux/amd64 -f Containerfile -t $(IMAGE):$(TAG) -t $(REF) .

push:
	$(ENGINE) push $(REF)

release: test image push

clean:
	rm -rf dist node_modules
