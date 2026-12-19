# Char

Char is a Rust workspace for a headless agent runtime and replaceable clients.
Both clients use the installed **Codex CLI with ChatGPT sign-in** by default.

## Run Char

Install stable Rust, a C compiler for bundled SQLite and the Codex CLI. Use
`codex login status` to check the active account. If needed, run `codex login`
and choose ChatGPT.

Run `make help` in the repository root to list commands.

| Command | Result |
| --- | --- |
| `make desktop` | Build and launch the desktop app |
| `make cli` | Build and launch the terminal app |
| `make build` | Build the workspace without launching either app |
| `make test` | Run all offline tests, including the headless UI tests |
| `make test-ui` | Run only the headless desktop tests |
| `make release` | Build optimized binaries and, on macOS, a locally signed `target/Char.app` |

### Desktop

Run `make desktop`. With Xcode installed, run `make release` and then
`open target/Char.app` to launch the macOS bundle.
The first build fetches a pinned Rune revision.

- Type immediately. Return sends, Shift+Return adds a line, and a follow-up during a reply steers it. Use Stop or Esc to interrupt.
- ⌘N starts a chat in the current folder. ⌘O or the folder control starts a chat in a different folder. Set `CHAR_WORKSPACE` to choose the launch folder explicitly.
- ⌘B toggles the sidebar and ⌘F searches chat titles. Switching chats keeps other work running. Review pending approvals above the composer.
- Quit the CLI before opening its profile in the desktop app. If the profile is busy, close the other client and click Retry.

The [desktop entry point](apps/desktop/src/main.rs) connects the [local host](crates/host/src/worker.rs)
to the [chat workspace](plugins/workspaces/chat/src/lib.rs) through [typed requests and events](crates/api/src/client.rs).
Only [the Rune renderer](crates/ui-rune/src/lib.rs) uses Rune. A GPUI renderer
would take the same chat state and event driver, and supply its own window,
editor, Markdown rendering, input handlers and native dialogs.

### Terminal

Start the CLI from the repository root with `make cli`.
An installed `char` or `cargo run --release` uses the same defaults.

Char opens the newest session for this folder and your default harness or creates one. Sending
a message starts Codex in the current folder. It can edit workspace files and
run commands. Char requests workspace-write access and routes on-request
approvals to you. It checks ChatGPT authentication before each submission
and leaves authentication to Codex. There is no API-key fallback.

- Enter sends text. While Codex works, send a correction to steer it.
- Ctrl+C stops the current work. Respond to a request with `/allow` or `/deny`.
- Use `/new Review`, `/list` and `/switch 1` to manage local sessions.
  To keep an unsent draft, press Ctrl+K and type a command without the slash.
- `/event ID TEXT` submits real work to the selected harness. Reusing an event
  ID with the same text and session suppresses a duplicate request.
- Use `/history` for older messages, Page Up and Page Down to scroll, Esc to
  return, and `/help` for commands. Ctrl+D quits.

Switching sessions leaves other work running. Exiting Char interrupts
unfinished work. After a restart, check the result before retrying. Char
never automatically resubmits an interrupted request.

## Storage

Char uses `~/.char` by default. Set `CHAR_HOME` or pass `--home DIR` to the CLI to use
another profile. One runtime opens a profile at a time. The local
`char.sqlite3` database contains plaintext conversations, tool activity,
drafts, event IDs and harness checkpoints. Keep it private.

Char binds a Codex conversation to the original folder, ChatGPT user ID and
Codex thread. Return to that folder to continue, or use `/new` in another
folder. The local timeline stays readable offline. Resuming requires the
original Codex thread. The captured conversation and tool items cannot
reconstruct a deleted native thread.

## Offline development

`make test` uses temporary profiles, an injected scripted harness
and a stub App Server. It requires no sign-in or model calls. Both default executables exclude the scripted harness.

Add renderer-independent chat tests in [chat.rs](apps/desktop/tests/chat.rs).
The [headless tests](apps/desktop/tests/ui.rs) run the desktop binary and check
Rune's element tree after starting a new chat or sending a message and receiving
a reply. Native macOS dialogs need a separate check in a real window.

To test manually, `cargo run --features scripted` adds the `/scripted` command.
Use it before sending any test messages. For an entirely offline profile,
set the default harness explicitly in that profile’s `config.json`.

```sh
profile=$(mktemp -d)
echo '{"default_harness":"local.scripted#harness","tick_ms":65}' > "$profile/config.json"
cargo run --features scripted -- --home "$profile"
```

To exercise the same offline profile in a window after quitting the CLI,
run `CHAR_HOME="$profile" cargo run -p char-desktop --features scripted`.

Try `slow` to steer a simulated response or `permission` to review a simulated
request. The default harness setting is `local.codex#harness`. The interactive
poll interval accepts 1–1000 milliseconds. Existing sessions keep their
original harness binding.

For piped input, use `/wait` to let the current work finish or reach an
approval before sending more lines. End of input waits for replies and
reports unresolved approvals. `/quit` exits immediately.

## Checks

```sh
cargo build --workspace --locked
cargo fmt --all --check
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
cargo test --workspace --locked
cargo test --workspace --all-features --locked
```

- [Runtime and implementation order](docs/adr/0002-char-runtime/README.md)
- [Plugin architecture](docs/adr/0001-extensible-workspaces/README.md)
