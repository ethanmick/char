# Char

Char is a Rust workspace for a headless agent runtime and replaceable clients.
The CLI currently runs an **offline scripted harness**. It simulates replies and
permission requests without contacting a model or running shell commands.

## Try it

With stable Rust and a C compiler for bundled SQLite, run `cargo run` from the
repository root. To keep an experiment separate, use `cargo run -- --home /path/to/profile`.

1. Send `hello`. The scripted reply includes the number of completed exchanges.
2. Send `slow`, then type a correction and press Enter while the reply streams.
   Try `slow` again and press Ctrl+C to stop.
3. Send `permission`, then enter `/allow` or `/deny`.
4. Type an unsent draft. Press Ctrl+K and enter `new Review`. Ctrl+K supplies
   the leading slash. Use `/list` and `/switch 1` to return to your draft.
5. Press Ctrl+D to quit. Run Char again to reopen the newest session.
   Use `/history` for older messages, Page Up and Page Down to scroll,
   Esc to return, and `/help` for commands.

While a session runs, you can switch away and see its progress in `/list`.
Exiting the runtime interrupts unfinished simulations. On restart Char preserves
partial replies and flags uncertain work. It never resubmits it automatically.

For a repeatable, noninteractive run, use a fresh profile and pipe lines to Char.
`/wait` advances work until it finishes or needs approval. End of input also
waits, while `/quit` exits immediately.

```sh
printf 'hello\n/wait\npermission\n/wait\n/deny\n/wait\n/event check-1 CI completed\n' | cargo run -- --home "$(mktemp -d)"
```

## Storage and configuration

Char uses `~/.char` by default. Set `CHAR_HOME` or pass `--home DIR` to override
it. Only one runtime opens a profile at a time. The local `char.sqlite3` database
contains plaintext conversations, drafts, event IDs and opaque harness checkpoints.
Keep the directory private. The scripted checkpoint stores a reply count. The
timeline is stored independently.

Optional `config.json` in that directory controls the default for new sessions
and interactive streaming speed. The interval is in milliseconds from 1 to 1000.

```json
{"default_harness":"local.scripted#harness","tick_ms":65}
```

Only the scripted harness is registered today. The next integration will use
the installed Codex CLI with ChatGPT subscription authentication. It is outside
this offline build.

## Development

```sh
cargo build --workspace --locked
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
```

- [Runtime and implementation order](docs/adr/0002-char-runtime/README.md)
- [Plugin architecture](docs/adr/0001-extensible-workspaces/README.md)
