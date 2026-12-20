.PHONY: ui-docs ui-agent ui-inspect ui-show ui-init ui-restore ui-types ios-demo dev dev-cli dev-ember dev-db ember ember-separate bench-sidebar sidebar sidebar-grouped sidebar-restore test-sidebar desktop cli build release test test-ui test-native-scroll help remote ios ios-build ios-device ios-install

desktop: ## Build and run the desktop app
	cargo run --locked -p char-desktop

ember: ## Run the menu-bar shell against the main Char checkout or CHAR_WORKSPACE
ember-separate: ## Run Ember alongside Char with separate chats in CHAR_HOME/ember
ember ember-separate:
	CHAR_SHELL=$@ CHAR_WORKSPACE="$${CHAR_WORKSPACE:-$$(git worktree list --porcelain | sed -n '1s/^worktree //p')}" cargo run --locked -p char-desktop

dev: ## Start desktop with a fresh offline copy of the current profile database
dev-cli: ## Start CLI with a fresh offline database copy
dev-ember: ## Start Ember with a fresh offline database copy
dev-db: ## Print the path of a fresh database copy without running migrations
dev dev-cli dev-ember dev-db:
	@./scripts/dev $@

VIEW ?= Chat
ui-docs: ## List the bundled docs, or read one with DOC=docs/ui-composition.md
	cargo run --quiet --locked -p char-desktop -- ui docs $(if $(DOC),"$(DOC)")

ui-agent: ## Print the customization guide for an agent
	cargo run --quiet --locked -p char-desktop -- ui agent

ui-inspect: ## List installed UI views, slots, plugins, commands and active shell
	cargo run --quiet --locked -p char-desktop -- ui inspect

ui-show: ## Print the bundled source for VIEW (default Chat)
	cargo run --quiet --locked -p char-desktop -- ui show "$(VIEW)"

ui-init: ## Export VIEW into the current profile without overwriting edits
	cargo run --quiet --locked -p char-desktop -- ui init "$(VIEW)"

ui-restore: ## Archive a VIEW override and use its bundled version
	cargo run --quiet --locked -p char-desktop -- ui restore "$(VIEW)"

ui-types: ## Print the installed TypeScript API
	cargo run --quiet --locked -p char-desktop -- ui types

sidebar: ## Export the bundled sidebar into this profile without overwriting edits
	cargo run --quiet --locked -p char-desktop -- sidebar init

sidebar-grouped: ## Install the example grouped by workspace into a fresh profile
	cargo run --quiet --locked -p char-desktop -- sidebar grouped

sidebar-restore: ## Archive a profile override and resume the bundled sidebar
	cargo run --quiet --locked -p char-desktop -- sidebar restore

bench-sidebar: ## Compare release worker layouts (default 1,000 sessions, override with SIZES)
	cargo build --locked --release -p char-desktop
	node packages/ui/bench.mjs "$${CARGO_TARGET_DIR:-target}/release/char-desktop" $(SIZES)

test-sidebar: ## Check the TSX API and incremental renderer
	cargo build --locked -p char-ui-runtime
	npm --prefix packages/ui test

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
	npm --prefix packages/ui test

test-native-scroll: ## Replay typing and scrolling in a temporary Mac window
	cargo build --locked --release -p char-desktop -p char-ui-rune --features scripted,rune/tooling
	./scripts/check-transcript-scroll "$${CARGO_TARGET_DIR:-target}/release/char-desktop"

.PHONY: test-linux
test-linux: ## Build the CLI and test the server and shared crates without the GUI or Node
	cargo build --locked -p char
	cargo test --locked --workspace --all-features \
		--exclude char-desktop --exclude char-ios --exclude char-ember \
		--exclude 'char-ui-*' --exclude char-views

test-ui: ## Run just the headless desktop tests
	cargo test --locked -p char-desktop --features scripted --test ui --test contributions --test comparison --test conversation --test customize --test reload

remote: ## Run the foreground application server with SSH bridge access
	cargo run --locked -p char -- serve --share

help: ## List available commands
	@awk -F ': ## ' '/^[a-z-]+: ## / { printf "  make %-18s %s\n", $$1, $$2 }' Makefile

ios: ## Launch the Rust client on a booted iPhone simulator
	./scripts/ios

ios-build: ## Build a signed iPhone simulator app
	./scripts/ios --build

ios-device: ## Build and sign Char for iPhone
	./scripts/ios --device

ios-install: ## Build, sign and install on a connected iPhone
	./scripts/ios --install

ios-demo: ## Try the worktree plugin in a booted simulator with an isolated Git repo and scripted runtime
	./scripts/ios-demo
