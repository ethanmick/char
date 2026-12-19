# ADR 0003 — Run a session on one host and control it from any client

| Record | Detail |
| --- | --- |
| Status | Proposed for adoption |
| Date | 2026-12-18 |
| Scope | Session identity, execution lifetime and access from multiple clients |
| Builds on | [Runtime and delivery](../0002-char-runtime/README.md) and [plugin ownership](../0001-extensible-workspaces/README.md#architecture-and-ownership) |
| Companion | [Mac mini implementation design](design.md) |

## Decision

**Every session belongs to one Char runtime. Any authorized client can attach to it. Changing the viewing device never moves the work.**

**Char is an embeddable Rust application with an optional application server.** Ship a self-contained Mac app and a self-contained CLI. Both use the [same typed application API](../0002-char-runtime/README.md#application-api) for queries, commands and observations. By default they embed the runtime and use native Rust calls and channels. The server exposes those operations to other processes over versioned JSON-RPC.

The profile owner chooses whether to enable external access and whether work should outlive the app. These are separate decisions.

| How Char runs | How clients connect | What happens on quit |
| --- | --- | --- |
| Embedded, the default | The desktop or CLI calls its runtime directly. No listener is required. | Exiting the owning process ends execution. Saved history remains. |
| Embedded with sharing enabled | The owning app keeps its native path. Other clients attach through the server adapter. | Attached clients can disconnect freely. Exiting the owning app also stops the server and runtime. |
| Headless with `char serve` | The CLI executable runs the runtime and server without a UI. Desktop and terminal clients attach to it. | Work continues after clients disconnect, for as long as the server process runs. Use OS supervision for unattended work. |

**One runtime owns a profile at a time.** If that runtime already exposes a server, attach to it. If the owner is unreachable or sharing is disabled, explain how to reconnect or enable sharing. Never start a competing runtime. Switching from embedded to headless execution requires stopping the embedded owner first. Enabling sharing alone cannot make an embedded session survive app exit.

## Vocabulary

| Term | Meaning |
| --- | --- |
| Host | The machine or execution environment where work runs. One host can hold several profiles. |
| Profile | A durable set of Char data and settings on a host, including its runtime identity, sessions and history. |
| Runtime | The logical owner of one profile’s sessions. Its identity survives process restarts. It alone writes that profile and controls its harnesses. |
| Application server | An optional adapter that exposes the runtime’s application API to other processes. It can run inside an app or headlessly. |
| Service | A headless Char process managed by the OS under the profile owner’s account. A restart preserves runtime identity, though active work may be interrupted. |
| Client | A CLI, desktop app or other authorized interface that can observe and control several runtimes. |

## The boundary to put in place now

```text
Desktop or CLI on the laptop
  └── Typed application API
       ├── Laptop profile → native Rust calls → embedded runtime
       └── Mini profile   → JSON-RPC over SSH → Mini server → Mini runtime
                                                    ↑
                              Mini desktop → private socket
```

One client can use both paths at once. Keep serialization at process boundaries. The native path can share immutable data directly. Across processes, send incremental changes and handles to stable snapshots. Keep large diffs, histories and tool output with their owner and fetch visible ranges. Use bounded streams for bulk transfers. [Data movement and Lantern measurements](../0002-char-runtime/README.md#process-and-data-movement)

Put the application boundary **above the harness**. The runtime owns the checkout binding, credentials, approvals, history and scheduled work. The Mini runs its own Codex with its own sign-in and native thread. A remote Codex adapter alone would leave session coordination on the laptop. Host selection must work with any harness or inference provider.

Address a session by **(runtime ID, session ID)** everywhere outside its runtime. The runtime ID is stable across changes of name, network address and route. Two machines can both have session 7. Reaching the Mini locally or over SSH yields the same reference. A profile copied for independent use needs a new runtime ID.

Char owns the application contract, identity, routing and execution policy. Connectors such as SSH are plugins usable by a headless runtime. Workspace plugins present host selection and organize sessions. Clients keep the execution host and checkout visible when creating work, reviewing changes or authorizing an action.

## Trust in v1

**In v1, the profile owner’s OS account is the only principal for interactive clients.** Embedded access stays in process. Separate local clients use a private socket restricted to that account. Remote clients verify the SSH host and authenticate as that account on the execution host. A runtime ID identifies a destination and grants no access.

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
| Require a service for every profile | Gives all profiles independent execution lifetime, but adds service management and interprocess communication to single-client local work. |
| Support embedded execution only | Keeps local startup simple but ties overnight work to the lifetime of an interactive app. |

## First working path

Run the desktop with its own embedded runtime on the laptop and `char serve` as a service on the Mini. Start work in the Mini’s checkout from the laptop over SSH on the tailnet. Close the laptop. Open Char on the Mini, answer a pending approval, then reopen the laptop and inspect the same conversation and diff. Repeat with a scheduled task while both clients are closed. The [implementation design](design.md) describes the sequence and checks.

Defer public relays, managed cloud provisioning, profile synchronization and live migration. A provisioned cloud host can use the same application contract. Moving work to another host requires an explicit handoff of context and files with authority at the destination.

## Consequences

- **Every client handles partial availability.** It must distinguish last-known state from live state even when only one host is offline.
- **Client and service releases can diverge.** Char must version the wire protocol and maintain a compatibility policy, including for local upgrades.
- **Core owns multi-client concurrency.** It must serialize conflicting changes and protect against duplicate submissions, stale controls and lost drafts.
- **Two access paths share one contract.** Test native and RPC behavior together. Before quitting, make clear whether work will continue or the runtime will stop, especially when other clients are attached.
- **Unattended work can stall overnight.** If a task needs approval at midnight, it may still be waiting in the morning. Scheduling it grants no extra permissions.
