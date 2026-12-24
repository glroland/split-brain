.PHONY: build test lint clean

build:
	cargo build --locked --release

lint:
	cargo fmt --check
	cargo clippy --locked --all-targets -- -D warnings

# The tests use a stand-in for Microsoft's API and start the real REST API
# (as a library), so none needs a Microsoft account.
test: lint
	cargo test --locked

clean:
	cargo clean
