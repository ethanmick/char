# Char

Char is a Rust workspace for a headless agent runtime and replaceable clients.
The CLI uses the installed **Codex CLI with ChatGPT sign-in** by default.

## Run Char

Install stable Rust, a C compiler for bundled SQLite and the Codex CLI. Use
`codex login status` to check the active account. If needed, run `codex login`
and choose ChatGPT. Start Char from the repository root with `cargo run`.
An installed `char` or `cargo run --release` uses the same defaults.

Char opens the newest session for your default harness or creates one. Sending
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

Char uses `~/.char` by default. Set `CHAR_HOME` or pass `--home DIR` to use
another profile. One runtime opens a profile at a time. The local
`char.sqlite3` database contains plaintext conversations, tool activity,
drafts, event IDs and harness checkpoints. Keep it private.

Char binds a Codex conversation to the original folder, ChatGPT user ID and
Codex thread. Return to that folder to continue, or use `/new` in another
folder. The local timeline stays readable offline. Resuming requires the
original Codex thread. The captured conversation and tool items cannot
reconstruct a deleted native thread.

## Offline development

`cargo test --workspace` uses temporary profiles, an injected scripted harness
and a stub App Server. It requires no sign-in or model calls. The default
Char executable excludes the scripted harness.

To test manually, `cargo run --features scripted` adds the `/scripted` command.
Use it before sending any test messages. For an entirely offline profile,
set the default harness explicitly in that profile’s `config.json`.

```sh
profile=$(mktemp -d)
echo '{"default_harness":"local.scripted#harness","tick_ms":65}' > "$profile/config.json"
cargo run --features scripted -- --home "$profile"
```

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
