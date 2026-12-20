# Session hooks

A session starts when Char accepts the first message or event. A new chat
can sit empty or hold a draft indefinitely without allocating a checkout.

The [local host](../crates/host/src/lib.rs) registers trusted Rust plugins
with [the runtime](../crates/core/src/lifecycle.rs). Each implements
`SessionHook` with a stable ID and an order. The first implementation is
[Git worktrees](../plugins/session/worktree/src/lib.rs). It runs locally
before the harness starts, so the agent receives the original input with
the correct working directory from the outset.

## What the runtime owns

1. **Configure.** A client sets an option by plugin ID. The plugin chooses
   what to remember for future chats. SQLite writes the draft session’s
   selection and the project preference together. The worktree plugin
   remembers Local or the repository default resolved when the choice is made.
   A manually selected base belongs to one chat.
2. **Prepare.** After checking for duplicate inputs and busy sessions,
   run hooks in ascending order, breaking ties by registration order.
   Each sees the previous working directory and its own option. A hook
   that allocates a resource returns a binding with the directory for the
   next hook and opaque recovery data. The project stays the same.
3. **Accept.** Prepare the harness in the final directory. Commit bindings
   and the first input in one transaction before polling the harness.
   If setup fails, unwind completed bindings in reverse order. A hook
   owns recovery for partial work before it returns a binding.
4. **Resume.** Subsequent turns verify the saved bindings. Missing plugins
   or mismatched directories block dispatch. History stays readable.
5. **Archive.** Stop or finish any reply first. In reverse order, let
   plugins record recovery data. Protect directories referenced by other
   chats. Persist the archived state before cleanup. Failure during cleanup
   leaves an archived conversation that can still be restored.
6. **Restore.** Reopen or rebuild resources in their original order.
   Only mark the chat active after every binding is available. A retry
   must tolerate resources already restored by an earlier attempt.

## What the Git plugin owns

The plugin creates a unique directory under the chosen root, checks out
the selected commit with `git worktree add --detach` and preserves the
project’s relative subdirectory. It checks the Git registration, canonical
paths and an ownership marker in Git’s worktree metadata before reuse.
Char suppresses Git hooks for its own setup and cleanup commands. The
agent’s subsequent commands use normal Git configuration.

A clean archive keeps the commit reachable with a local ref. The plugin
rechecks the checkout before an unforced removal. It leaves uncertain
or dirty work on disk. A future plugin that saves edits or manages build
artifacts can run before this cleanup. Copying secrets, deciding what to
commit and publishing changes remain separate decisions.

## Limits

These hooks run synchronously on the local runtime thread. A large checkout
can delay other requests while Git runs. Filesystem operations and SQLite
do not share a transaction. A process crash during setup can leave an
unbound worktree. Char does not automatically prune unknown directories
or expire archive refs. Installing third-party code and sandboxing plugins
are separate from this built-in API.
