# Controlling a Mac mini session from two Macs

Implementation companion to [ADR 0003](README.md). The desktop, Ember and terminal find the local owner on demand. Install neither a login item nor a privileged daemon. The same client can also control a separately managed owner on the Mini.

Share the typed operations across native and remote clients. Keep channel handles, callbacks, local filesystem paths and wire encoding behind their respective adapters. Make the owning process responsible for the work loop. Disconnecting an observer only releases that subscription.

## 1. Route application operations locally

Persist an opaque runtime ID on first profile open. Resolve legacy bare IDs only within their originating profile. Keep endpoint addresses and display names in a client directory keyed by runtime ID.

```rust
struct SessionRef { runtime: RuntimeId, session: SessionId }
struct WorkspaceRef { runtime: RuntimeId, workspace: WorkspaceId }
```

Use an asynchronous application client in both the CLI and desktop. List hosts and sessions independently of opening a session. Connecting to a host must never create a conversation. Route requests, errors and updates by reference. Keep selection, scrolling and provisional edits on each device. Exercise two isolated profiles through in-process adapters first.

Default new work to this Mac on first launch. After host selection, list the existing checkouts registered with that runtime. The client sends a workspace reference. The runtime resolves it to an authorized local directory for the harness, file reads and diffs. For older sessions recover the original folder from a verified binding or ask the owner to choose it. Never default to the service’s working directory. Uncommitted laptop changes stay on the laptop.

## 2. Make concurrent actions safe before accepting a second client

| When | Required state and behavior |
| --- | --- |
| Sending a mutation | Generate an operation ID before sending. Retain it across retries. Store the receipt and resulting reference with the accepted change. Return the recorded result on an identical retry and reject conflicting reuse. |
| Starting work | Assign a run ID before publishing active work. Require it for steering and Stop. Keep runtime acceptance separate from harness acceptance. Reconcile uncertain delivery before retrying the harness. |
| Asking for approval | Identify each pending request within the run. Accept a decision only for that live request. Consume it once and notify all observers. |
| Saving or sending a draft | Compare the expected draft version independently of streaming revisions. Clear only the submitted version. Preserve unsent text for review on conflict. |

Return a consistent snapshot with the session revision, current run, pending request, draft version and a page of history. Subscribe from that revision. For the first implementation, refresh the snapshot on a gap or reconnect. A subscription that has already missed changes must signal a gap. Replay can be added later. Bound each observer’s queue and refresh slow viewers independently of execution.

## 3. Attach or start locally

[Discovery](../../../crates/host/src/background.rs) attempts a local handshake before spawning. The child starts in its own process group with independent standard streams and returns a startup result through a bounded wait on a private pipe. It acquires the profile lock before migrations, recovery or socket publication. A losing launcher retries discovery. A timed-out launch leaves an existing owner alone. Explicit `--attach` never starts a process.

The writer tracks live observers and active runs. Only their simultaneous absence permits idle shutdown. An approval is active work. The runtime ID is durable. An app upgrade takes effect for execution when the next owner starts. An embedded process uses the direct Rust endpoint internally and exposes the same typed application operations to other clients over JSON-RPC.

The local-only endpoint is `rpc/local.sock`. A remotely enabled owner binds `rpc/char.sock` instead, retaining compatibility with existing bridges. Local clients accept either endpoint. The SSH bridge and pairing command use only the latter. Keep the socket directory private to the owning OS account. Changing the remote-access setting requires restarting the owner. Clients never enable remote access on a running local-only owner.

[Development launches](../../../scripts/dev) start with a fresh SQLite backup and a distinct runtime ID. The source connection pins a read transaction before copying. Test both an old schema and a live WAL with pending deliveries. Check that migration, recovery, draft edits and destructive SQL in the copy leave the source unchanged.

## 4. Connect over SSH

Configure the Mini’s SSH destination once. Open a bridge over SSH standard I/O to the existing socket on the Mini. Only the bridge exits on disconnect. Bind the expected runtime ID at setup after SSH host verification. Require no public Char listener or central account.

Use the same handshake over the private socket and SSH bridge. Exchange runtime identity, supported protocol versions and capabilities before enabling commands. Choose a common version and expose only supported actions. Reject unexpected identities or incompatible versions. Keep other hosts available and identify which endpoint needs attention.

## 5. Schedule on the Mini

Store the schedule and its target on the Mini. A local trigger submits an event through the [delivery path](../0002-char-runtime/README.md#work-can-arrive-without-a-window), keyed by schedule ID and intended firing time. Repeated delivery of one occurrence must produce one submission. Keep approvals pending without viewers. Define missed-run policy before promising catch-up after host downtime.

## Operational checks

Exercise the same queries, commands and observations in process, over the socket and through SSH. Compare the resulting state and verify identical permission checks.

- Race desktop and CLI startup. Verify both attach to one owner. Confirm bridge access fails until explicitly enabled and a phone needs its pairing key. Repeat using an embedded host and verify the owning client retains its direct call path.
- Close an attached client and verify work continues. Quit the embedded owner and verify the endpoint disappears. Repeat with a headless owner and verify quitting both clients leaves the run active. Attempt a second profile open with sharing disabled and verify the lock prevents a second owner.
- Open a large diff while a reply streams. Measure bytes crossing the application boundary. Scrolling should fetch visible ranges and bounded prefetch against a stable snapshot. Neither the complete patch nor the entire session history should appear in update notifications.

Then exercise the two-Mac workflow with a persistent server on the Mini.

1. Connect two clients to two profiles with overlapping session IDs. Verify that listing hosts creates no work, routes resolve to the correct checkout and a disconnected host leaves the other usable.
2. Drop the connection after submission but before acknowledgment. Retry with the original operation ID. Verify one run, progress with zero viewers and matching history on reconnect.
3. Race two decisions. Replay the losing answer against a new approval and a stale Stop against a new run. Verify neither takes effect. Race draft edits and confirm the losing client retains its text.
4. Force a revision gap, an unexpected runtime ID and incompatible protocol versions. Verify recovery from the gap and refusal to dispatch to either invalid endpoint.
5. Schedule a real checkout task on the Mini, quit both clients, return from the laptop and inspect the Mini’s changes. Exercise an approval with no viewers. Repeat one schedule occurrence and verify a single submission.
6. Restart the service mid-run. Verify the runtime identity survives. Surface interrupted or uncertain work without automatically repeating it.

## Implemented client surface

Milestones 1–4 provide automatic background ownership, optional embedding, opt-in remote access, a foreground server
and the SSH connector. [Setup instructions](../../../README.md#run-sessions-on-another-machine)
cover both Macs and Linux. Scheduling and OS service management remain deferred.

- [Application types](../../../crates/api/src/client.rs) define the operations.
  A catalog contains runtime identity, registered workspaces, harness capabilities
  and session summaries. The session number is scoped to that catalog's runtime.
  Use a full session or workspace reference when routing between hosts.
- [Client](../../../crates/client/src/lib.rs) works with a native endpoint or an
  RPC endpoint. Opening a session atomically selects its stream and returns the
  snapshot. Each connection observes one detailed timeline plus status changes
  for the rest. Take another snapshot after a gap. The first page has at most
  50 items and older pages use the earliest persisted item ID as a cursor.
- [Routes](../../../crates/client/src/routes.rs) runs connections independently
  for workspace plugins. [Chat](../../../plugins/workspaces/chat/src/lib.rs)
  keeps selection, unsaved edits and the host list outside the renderer.
  The [CLI](../../../apps/cli/src/main.rs) targets one runtime per invocation.
- [Host](../../../crates/host/src/worker.rs) serializes commands on one writer.
  Owner connections can see every session, browse host directories and register
  any accessible absolute path. The optional `workspaces` configuration seeds
  suggestions. Legacy sessions with no verified folder stay read-only until
  the local owner uses `char bind` with the profile closed.
  Commands carry the observed run, approval
  and draft versions. Run and approval IDs are the session revisions where they
  began. Reuse the original operation ID and arguments after a lost creation
  or submission response. Receipt acceptance and harness completion are separate.
  Neither reconnect nor restart automatically resends work.
- [Protocol v1](../../../crates/rpc/src/lib.rs) uses newline-delimited JSON-RPC
  2.0 with a limit of 8 MiB per frame. Negotiate version and capabilities using
  `char.hello`, check the runtime ID, issue `char.request` calls, and consume
  `char.changed` notifications. There is one outstanding call per connection.
  [OpenSSH](../../../plugins/connectors/ssh/src/lib.rs) runs a byte bridge to
  the existing private socket. No TCP listener is needed for Char.
  Oversized pages return a smaller contiguous page. A single oversized item
  returns `rpc.size` without disconnecting. An oversized notice signals a gap.
  The `folders` capability adds runtime-scoped `Browse` and `Register`.
  Directory listing happens on the connection thread, outside the writer.
  Bulk artifact transfer and large diff viewers remain separate future work.

The [phone model](../../../apps/ios/src/lib.rs) starts a route per paired
runtime without opening a local profile. [Pairing](../../../crates/client/src/directory.rs)
extends the connector interface. The [device SSH adapter](../../../plugins/connectors/ssh/src/device.rs)
checks the host key from setup, authenticates a per-pairing key and verifies
the runtime ID before issuing commands. The [Rune phone view](../../../apps/ios/src/view.rs)
uses the same chat workspace and typed events as desktop.

[Host tests](../../../apps/cli/tests/hosts.rs) exercise cross-client controls,
lost acknowledgments, owner access and profile identity and an actual server subprocess.
[Chat tests](../../../apps/desktop/tests/chat.rs) cover overlapping IDs, connection
loss, recovery and selection. The [protocol tests](../../../crates/rpc/src/lib.rs)
check incompatible clients and incremental text delivery.
