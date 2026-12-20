# ADR 0003 — Run a session on one host and control it from any client

| Record | Detail |
| --- | --- |
| Status | Amended 2026-12-19 |
| Date | 2026-12-18 |
| Scope | Local runtime discovery, execution lifetime, remote access and development copies |
| Builds on | [Runtime and delivery](../0002-char-runtime/README.md) and [plugin ownership](../0001-extensible-workspaces/README.md#architecture-and-ownership) |
| Companion | [Mac mini implementation design](design.md) |

## Decision

**Every session belongs to one Char runtime. Any authorized client can attach to it. Changing the viewing device never moves the work.**

**Desktop, Ember and the CLI find or start the same background runtime automatically.** This amends the original embedded default in [ADR 0002](../0002-char-runtime/README.md). A person building Char in Char should be able to replace a window, open the terminal client and try a new shell while the original agent keeps working. Each view owns its selection and in-progress edits. Every client observes the same committed session history, draft versions, approvals and active runs.

Separate three decisions. Local attachment is automatic. Remote access requires the owner to enable the SSH bridge, and a phone also requires explicit pairing. Execution lifetime depends on the owner process.

| Owner | Startup | After the last client disconnects |
| --- | --- | --- |
| Background, default | First local client launches the same executable in runtime mode. Later clients attach. | Keep running for active work and pending approvals. Exit after three idle seconds by default. Set `idle_seconds` to zero to stay available. |
| Foreground | Run `char serve` explicitly, optionally under OS supervision. | Continue until the server exits. Use `char serve --share` for an always-available remote host. |
| Embedded | Select `"embedded": true` for a process-bound lifetime. Other local clients can still attach. | Exiting the owning process interrupts its work. Closing an attached client only disconnects it. |

**One runtime owns a profile at a time.** SQLite can serve multiple readers. Char holds a separate file lock because only one process may recover interrupted sessions, migrate the database, drive harnesses and act on approvals. Concurrent launches must converge on one owner. Wait for readiness, verify runtime identity and protocol, and surface failures. Never steal a lock, silently switch profiles, repeat a submission to recover a connection or kill a running owner to install an update. An older embedded owner with no socket must finish and quit before the new default takes over.

## Build Char in Char

An isolated development launch explicitly creates a **new profile from a live snapshot**. This is distinct from a separate empty profile and from opening another client. It must work while an agent is modifying Char and its source database continues to receive writes.

1. Use the [SQLite online backup API](https://www.sqlite.org/backup.html) through a read-only source connection. Include committed WAL state. Never open the source through the candidate runtime, run recovery on it, or copy a live database with a plain file copy.
2. Allocate a fresh private directory outside the checkout. Preserve the schema version, history, drafts, setup records and receipts. Assign the copy a distinct runtime identity before it can serve clients. Older schemas obtain their identity during migration.
3. Start the candidate build with the copy as its home. Give it its own lock, socket and settings. Exclude host connections, pairing credentials and access grants. Disable remote sharing and Codex restoration. A copied worktree record can still name the original checkout, so block operations that could remove or restore it.
4. Make the distinction visible. Keep the copy available for inspection and SQL experiments. A failed backup stops the launch. Another launch makes another copy. There is no merge back.

The developer commands are [documented here](../../../README.md#development-database-copies). They isolate the database. They cannot sandbox arbitrary code that explicitly opens a different file. New worktree creation still uses Git on the selected repository.

## Vocabulary

| Term | Meaning |
| --- | --- |
| Host | The machine or execution environment where work runs. One host can hold several profiles. |
| Profile | A durable set of Char data and settings on a host, including its runtime identity, sessions and history. |
| Runtime | The logical owner of one profile’s sessions. Its identity survives process restarts. It alone writes that profile and controls its harnesses. |
| Application server | An adapter that exposes the runtime’s application API to other processes. It can run inside an app or headlessly. |
| Service | A headless Char process managed by the OS under the profile owner’s account. A restart preserves runtime identity, though active work may be interrupted. |
| Client | A CLI, desktop app or other authorized interface that can observe and control several runtimes. |

## The boundary to put in place now

```text
Desktop, Ember or CLI on the laptop
  └── Typed application API
       ├── Laptop profile → private socket → background runtime
       └── Mini profile   → JSON-RPC over SSH → Mini server → Mini runtime
                                                    ↑
                              Mini desktop → private socket
```

One client can use both paths at once. Keep serialization at process boundaries. The native path can share immutable data directly. Across processes, send incremental changes and handles to stable snapshots. Keep large diffs, histories and tool output with their owner and fetch visible ranges. Use bounded streams for bulk transfers. [Data movement and Lantern measurements](../0002-char-runtime/README.md#process-and-data-movement)

Put the application boundary **above the harness**. The runtime owns the checkout binding, credentials, approvals, history and scheduled work. The Mini runs its own Codex with its own sign-in and native thread. A remote Codex adapter alone would leave session coordination on the laptop. Host selection must work with any harness or inference provider.

Address a session by **(runtime ID, session ID)** everywhere outside its runtime. The runtime ID is stable across changes of name, network address and route. Two machines can both have session 7. Reaching the Mini locally or over SSH yields the same reference. A profile copied for independent use needs a new runtime ID.

Char owns the application contract, identity, routing and execution policy. Connectors such as SSH are plugins usable by a headless runtime. Workspace plugins present host selection and organize sessions. Clients keep the execution host and checkout visible when creating work, reviewing changes or authorizing an action.

## Trust in v1

**In v1, the profile owner’s OS account is the only principal for interactive clients.** Embedded access stays in process. Separate local clients use a private socket restricted to that account. Only an explicitly shared runtime exposes the endpoint used by Char’s SSH bridge. An unrestricted shell as the same OS user can exercise local privileges independently of Char. Remote clients verify the SSH host and authenticate as that account on the execution host. A runtime ID identifies a destination and grants no access.

Owner clients can browse and register folders and control all sessions. Configured folders are suggestions. The runtime enforces session bindings, plugin grants and approvals on both paths. Record who requested an operation separately from how the connection authenticated. Future agent delegation requires explicit grants enforced by the destination for the requesting agent, target workspace and permitted actions. A connection established by the owner cannot by itself authorize an agent to start work. Separate users, device-specific roles and delegated approvals are outside v1.

## Two clients and a broken connection

- **Observe.** A reconnecting client can recover current work, history and pending approvals. A slow or absent viewer cannot stall the harness.
- **Disconnect.** Mark a disconnected host offline and its displayed state as last known. Keep other hosts usable. Never infer cancellation, run locally as a fallback or queue an approval for later delivery.
- **Retry.** Retrying a creation or submission after a lost acknowledgment must not duplicate work. If harness acceptance is uncertain, reconcile before repeating an external effect.
- **Control.** Steering and Stop apply only to the intended run. The runtime accepts one answer per pending request. A delayed Allow must never authorize the next request.
- **Edit.** A stale client cannot silently overwrite or clear another client’s newer draft.
- **Run unattended.** Schedules execute on the owning host. Required approvals wait for the owner even when no clients are connected.

## Alternatives considered

| Alternative | Why we chose a different approach |
| --- | --- |
| SSH into a terminal multiplexer and run the CLI | Keeps a terminal alive across disconnects. Every device still has to find and operate that terminal. Native clients cannot combine sessions or act directly on pending approvals. |
| Synchronize profiles between machines | Replicates history, but cannot transfer a running process or its checkout. Independent writers could dispatch the same work or answer an approval twice. |
| Use a globally unique session ID alone | Prevents collisions, but locating the owner still requires a directory or discovery. A composite reference names the routing destination directly and preserves existing session IDs. |
| Require a central relay and account from day one | Could simplify discovery and access across networks. It adds an operated service, an identity system and a dependency for a two-Mac workflow already reachable through SSH. |
| Require an installed OS service | On-demand launch gives ordinary clients independent lifetimes without a login item or service installation. |
| Support embedded execution only | Keeps local startup simple but ties overnight work to the lifetime of an interactive app. |

## First working path

Start the desktop and Ember on the laptop and `char serve --share` on the Mini. Quit both laptop clients mid-run and return through the CLI. Verify the local run is still active or completed. Start work in the Mini’s checkout from the laptop over SSH on the tailnet. Close the laptop. Open Char on the Mini, answer a pending approval, then reopen the laptop and inspect the same conversation and diff. Repeat with a scheduled task once scheduling ships. The [implementation design](design.md) describes the sequence and checks.

Defer public relays, managed cloud provisioning, profile synchronization and live migration. A provisioned cloud host can use the same application contract. Moving work to another host requires an explicit handoff of context and files with authority at the destination.

## Consequences

- **Every client handles partial availability.** It must distinguish last-known state from live state even when only one host is offline.
- **Client and service releases can diverge.** Char must version the wire protocol and maintain a compatibility policy, including for local upgrades.
- **Core owns multi-client concurrency.** It must serialize conflicting changes and protect against duplicate submissions, stale controls and lost drafts.
- **Two access paths share one contract.** Test native and RPC behavior together. Before quitting, make clear whether work will continue or the runtime will stop, especially when other clients are attached.
- **Unattended work can stall overnight.** If a task needs approval at midnight, it may still be waiting in the morning. Scheduling it grants no extra permissions.
