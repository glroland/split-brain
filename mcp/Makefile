-include ../config.mk

.PHONY: build test lint clean

build:
	cargo build --locked --release

lint:
	cargo fmt --check
	cargo clippy --locked --all-targets -- -D warnings

# The tests start the real REST API (as a library) against a fake Keycloak realm.
test: lint
	cargo test --locked

clean:
	cargo clean
