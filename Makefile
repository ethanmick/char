.PHONY: desktop cli build release test test-ui help remote

desktop: ## Build and run the desktop app
	cargo run --locked -p char-desktop

cli: ## Build and run the terminal app
	cargo run --locked -p char

build: ## Build the workspace without launching either app
	cargo build --locked --workspace

release: ## Build release binaries and bundle Char.app on macOS
	cargo build --locked --release -p char
ifeq ($(shell uname -s),Darwin)
	./scripts/bundle-macos
else
	cargo build --locked --release -p char-desktop
endif

test: ## Run all offline tests, including headless UI tests
	cargo test --locked --workspace --all-features

test-ui: ## Run just the headless desktop tests
	cargo test --locked -p char-desktop --features scripted --test ui

remote:
	@echo "The remote session service hasn't been implemented yet." >&2
	@exit 1

help: ## List available commands
	@awk -F ': ## ' '/^[a-z-]+: ## / { printf "  make %-10s %s\n", $$1, $$2 }' Makefile
