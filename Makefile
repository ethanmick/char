.PHONY: desktop cli build release test test-ui help remote ios ios-build ios-device ios-install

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

remote: ## Run the foreground application server
	cargo run --locked -p char -- serve

help: ## List available commands
	@awk -F ': ## ' '/^[a-z-]+: ## / { printf "  make %-10s %s\n", $$1, $$2 }' Makefile

ios: ## Launch the Rust client on a booted iPhone simulator
	./scripts/ios

ios-build: ## Build a signed iPhone simulator app
	./scripts/ios --build

ios-device: ## Build and sign Char for iPhone
	./scripts/ios --device

ios-install: ## Build, sign and install on a connected iPhone
	./scripts/ios --install
