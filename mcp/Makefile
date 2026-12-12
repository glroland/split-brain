-include ../config.mk

VERSION  := $(shell cat ../VERSION)
ENGINE   ?= podman
REGISTRY ?= registry.example.com
PROJECT  ?= split-brain
IMAGE    := mcp
TAG      ?= $(VERSION)
REF      := $(REGISTRY)/$(PROJECT)/$(IMAGE):$(TAG)

.PHONY: build test lint image push release clean

build:
	cargo build --locked --release

lint:
	cargo fmt --check
	cargo clippy --locked --all-targets -- -D warnings

# The tests start the real REST API (as a library) against a fake Keycloak realm.
test: lint
	cargo test --locked

# The context is the repository root: see Containerfile.
image:
	$(ENGINE) build --platform linux/amd64 -f Containerfile -t $(IMAGE):$(TAG) -t $(REF) ..

push:
	$(ENGINE) push $(REF)

release: test image push

clean:
	cargo clean
