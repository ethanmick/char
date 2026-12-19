# ADR 0002 — Char’s runtime and first working application

| Record | Detail |
| --- | --- |
| Status | Proposed for adoption |
| Date | 2026-12-18 |
| Scope | Application, harness and storage boundaries, session continuity and event delivery |
| Companion | [ADR 0001 — A native workspace with replaceable product features](../0001-extensible-workspaces/README.md) |

## Decision

**Build a headless Rust application that can run inside a desktop process.** The CLI and every graphical experience use the same application API. The runtime owns sessions and durable work. Harnesses execute it. Plugins supply the experience and integrations. We should be able to replace the entire UI and continue the same conversation.

The first milestone is **Char can build Char**. Open this repository, describe a change in text, see the agent inspect and edit files, approve or stop an operation, watch the checks run, restart Char and continue the conversation. A returning user should also be able to read a months-old discussion after the harness has cleaned up its files.

Longer term, people should be able to delegate ongoing work and return when their judgment is needed. Keep the session useful for thinking, planning and review as well as coding. Projects, team coordination and recurring responsibilities can evolve independently of the session model.

## Build in this order

Each step should be usable and testable before adding the next. Create packages as they earn their place in the Rust workspace.

| Step | Build | Evidence to move on |
| --- | --- | --- |
| 1. Rust workspace | CLI, API and core packages, workspace formatting and linting | Build, test and launch the CLI. Core has no concrete harness, database or GUI dependencies. |
| 2. Headless conversation | Sessions and a deterministic scripted harness plugin | Submit text, observe incremental replies, switch sessions, steer, answer a permission request and cancel offline. Trigger work from a synthetic event. |
| 3. Persistence | SQLite migrations, configuration overrides, drafts, history and the harness archive contract | Restart mid-conversation. Recover the draft and partial reply and identify an uncertain submission without sending it twice. |
| 4. Codex | A Rust harness plugin for the installed Codex App Server using the existing ChatGPT subscription | From the CLI, discover or create a session, inspect tools, approve or decline, interrupt and resume. Make and test a change to Char. Run the [recovery test](#recovery-test). |
| 5. Desktop chat | One native window, session switching, transcript, text composer, approval and stop controls | Develop Char from its own window. Switch mid-stream, reopen and continue. The CLI still works unchanged. |

Start using Char for real development at step 5. Make session references and the application client aware of the owning runtime as the clients take shape. The proposed next milestone is to [control a persistent Mac mini session from both Macs](../0003-session-hosts/README.md#first-working-path). [ADR 0001](../0001-extensible-workspaces/README.md) describes the wider extension experience. Its full distribution and customization checks belong to later releases.

## Package boundaries

Keep applications, reusable Rust crates and first-party plugins together in the monorepo. The executable assembles the chosen implementations at startup. Add packages only when needed for the current step.

| Owner | Responsibilities |
| --- | --- |
| `apps/cli` and `apps/desktop` | Embed the local application by default and attach to other runtimes as needed. Desktop owns OS windows and platform integration. The CLI also provides the proposed headless `char serve` entry point. |
| `crates/host` | Assemble the runtime with storage and harnesses. Drive the same work loop in embedded and headless processes. |
| `crates/api` | Typed queries, commands, observations, identifiers and capability descriptions shared with clients. |
| `crates/core` | Session behavior, drafts, approvals, service selection, work delivery and the contracts it needs from storage and harnesses. |
| `crates/storage-sqlite` | Schema, migrations, transactions, ordered archive records and paged reads. |
| `crates/ui-rune` | Native editing, accessibility, layout, scrolling, virtualization and painting. |
| `plugins/harnesses/` | Codex by default, a scripted test fixture and Freehand later. |
| `plugins/providers/` | Future inference integrations, selected by harnesses that need them. Codex handles inference itself. The scripted harness uses none. |
| `plugins/workspaces/` | Future replaceable experiences, starting with desktop chat. |

Core must compile without Rune, SQLite, ACP or any concrete harness. A client can depend on the application API without depending on those implementations. Keep harness-specific data formats behind their adapters. A built-in contribution can register directly at startup using the same IDs and contracts a separately installed plugin will use.

### Application API

- **Queries** return a snapshot of session summaries, a range of timeline items, drafts, effective settings or available capabilities.
- **Commands** express an intention such as create a session, submit input, answer an outstanding request or stop work. The runtime checks grants and current state at dispatch, including when invoked headlessly.
- **Observations** deliver scoped changes after a snapshot. Give snapshots a revision so a client can detect gaps, refresh and reconnect without missing work. Closing an observer releases its interest. Only an explicit stop command requests cancellation.

The workspace owns selection, tabs and scroll position. Native editors own focus, selection and provisional input. The runtime owns the editable draft for each session.

### Process and data movement

Run the desktop or CLI and its embedded runtime in one process by default. Use asynchronous Rust calls, bounded channels and shared immutable data. Keep storage, harness I/O and expensive transformations off the UI thread. [ADR 0003](../0003-session-hosts/README.md#decision) proposes an optional server adapter for other processes to use the same application operations. Keep wire formats at process boundaries, including those for external harnesses and independently installed workers.

The earlier Lantern experiment on an M2 Pro measured a median 26 ms to move 100 MiB through a pipe and 221 ms to encode, transfer and decode it as JSON. Paging a 112 MiB synthetic patch reduced a typical response to about 2 KiB. These measurements used warm data and excluded painting. They motivate the interface, without setting a performance target for Char.

For a large Git comparison, ask Git directly for changed paths and statistics. Generate patches as needed. The service that owns a patch can stream and index it once, then expose a handle to a stable snapshot. A native viewer requests visible ranges and prefetches nearby lines. A layout plugin can place the viewer using only the handle. If the working tree changes, invalidate or replace the snapshot before combining results.

Apply the same rule to transcripts, terminal output, tool results and attachments. Batch streamed text, bound outstanding work and cancel obsolete reads. When a harness sends a large result inline, avoid duplicating it through every subscriber. Measure time to first useful content, input latency, peak memory and bytes crossing each boundary. Test with a large diff while a reply streams. The [extension performance contract](../0001-extensible-workspaces/README.md#performance-contract) covers worker IPC and graphics.

### Configuration and identity

Ship a working default profile. Begin with a small built-in registry and a configuration file containing the default harness and interactive polling interval. Add workspace, composer and dictation choices when those features ship. Changing a default affects new choices. Existing sessions retain their bindings. A missing implementation leaves the saved choice intact and explains how to restore it.

Keep package ID and local contribution ID as separate values. The proposed external spelling uses a reverse-DNS package and a `#` separator, for example `com.example.chat#workspace` and `com.example.chat#session.new`. The separator makes ownership unambiguous even when both parts contain dots. Example namespaces are illustrative. Choose a controlled publisher namespace before persisting production IDs. [Registration rules](../0001-extensible-workspaces/README.md#plugin-and-contribution-ids)

## Sessions

A **session** is a persistent interaction with an intelligence. Give it a stable Char ID. Resolve an external session by harness identity, connection scope and opaque harness handle. Preserve the execution context needed to reconnect, including the working directory when required. A conversation can also be discovered elsewhere. Several views can observe it through a single runtime attachment.

| Term | Meaning |
| --- | --- |
| Harness | Runtime managing agent context, tools and execution, such as Codex or Char’s Freehand harness |
| Provider | Inference service used by a harness |
| Model | Particular model selected for inference |
| Connection | Account or endpoint through which access is authorized |
| Protocol | How an adapter communicates with an external harness, such as the Codex App Server protocol or Agent Client Protocol (ACP) |
| Agent | Configured identity, instructions, capabilities and choice of harness. One agent can use many sessions. |

Keep these parts independent within a session.

- **Timeline.** Ordered messages with typed content, tool calls and results, file changes, plans, compactions and other activity. Keep stable local item identities, preserve source information and apply incremental updates. Retain turn IDs and relationships when supplied. A turn is an optional grouping.
- **Execution.** Track foreground activity, background work and outstanding requests separately. An agent can start work without a user message. Several inputs can contribute to one activity. Foreground idle can coexist with a running terminal. After a disconnect, report unknown state until reconciled.
- **Local state.** Keep drafts, display metadata and references to archived data available independently of a live connection. A plugin can organize sessions without acquiring their private contents.

Separate the history a person can read from the context a harness sends to a model. Compaction can change the latter while the original conversation remains available. This distinction also appears in the [Vercel AI SDK message model](https://ai-sdk.dev/docs/reference/ai-sdk-core/ui-message). [AG-UI](https://docs.ag-ui.com/concepts/events) illustrates snapshot and incremental updates for clients.

### Harness API

Use Codex by default in both development and release builds. Start the harness on the first submission. Automated tests inject a scripted harness or a simulated App Server and use isolated storage. For manual testing, the optional `scripted` feature registers the fixture alongside Codex. Selecting the fixture requires an explicit session or profile choice. Never reassign an existing session to another harness.

The adapter creates or attaches to a session, submits input, streams activity, answers requests and interrupts work. Expose actual support for discovery, read-only history, resume, streaming, steering, interruption, attachments, configuration, approvals, questions and recovery. Clients use these capabilities to decide which actions to offer. Use negotiated extensions or a native adapter for missing functionality. Preserve namespaced details and offer a generic presentation for unfamiliar activity. Never infer a grant from advertised support.

Track input acceptance and work completion independently. Reconcile replayed history separately from live activity. A replay can omit earlier material or change item IDs. Stage it before replacing a view, preserve the local archive and never execute historical tools or approvals. Switching harnesses creates a linked session unless an explicit migration is supported.

### Codex through its installed CLI

Launch [`codex app-server`](https://developers.openai.com/codex/app-server/) over standard I/O from Rust. Map threads, turns, items, approval requests, steering and interruptions into the harness API. Use Codex’s existing connection and tool execution. Require [ChatGPT sign-in](https://developers.openai.com/codex/auth/) for subscription usage. Check the active account before dispatch, direct signed-out users to Codex login and stop if API-key authentication is active. Never read token files, switch billing paths automatically or ask for an API key. Keep protocol types inside the plugin.

The installed Codex CLI 0.178.0 exposes App Server and has no built-in ACP command. The [ACP Rust SDK](https://github.com/agentclientprotocol/rust-sdk) implements ACP endpoints. Translating between ACP and App Server is the separate job of [codex-acp](https://github.com/agentclientprotocol/codex-acp). Calling App Server directly keeps the installed CLI sufficient and leaves Char responsible for maintaining that mapping.

## Storage and recovery

Archive as the conversation happens. Waiting until someone opens an old session leaves recovery at the mercy of harness cleanup. For existing sessions, import only authorized history and record any gaps.

| Representation | Owner and purpose |
| --- | --- |
| Char history | Core persists the timeline, draft, binding, configuration, delivery records and references to large artifacts. People can read it offline even if the harness is gone. |
| Native archive | The harness adapter captures ordered, opaque records, format and harness versions, associated files and dependencies needed for restoration. Core stores and retrieves them without interpreting the format. |

Use SQLite initially. Keep credentials in the OS credential store. Treat transcripts and raw tool output as sensitive. Apply explicit retention, access and deletion policies to both representations and their attachments. A routine harness cleanup must leave authorized Char history intact. Respect intentional erasure and organization policy.

For each harness, document what can be imported, continuously captured, restored natively and carried into a new conversation. Record the last successful capture and surface gaps while they can still be repaired. A successful agent response alone proves nothing about the archive.

- **Codex.** Use [App Server](https://developers.openai.com/codex/app-server/) for reading, paging and resuming an existing thread. Save the binding before submitting a turn. Archive completed message and tool items separately from the display timeline. These items alone cannot replace [native rollout records](https://github.com/openai/codex/blob/rust-v0.178.0/codex-rs/rollout/src/recorder.rs) and referenced parent history for forks. In [0.178.0](https://github.com/openai/codex/blob/rust-v0.178.0/codex-rs/app-server-protocol/src/protocol/v2/thread.rs), path-based resume is experimental and supplied history is reserved for Codex Cloud. Native restoration after deletion remains unproven.
- **Freehand (later).** Persist the last accepted working context, pending inputs and tool outcomes alongside the full timeline. Recreate the editable file from the saved state. After a crash, surface any command whose outcome is unknown before considering a retry.
- **Claude Code (later).** Local transcripts [normally expire after 30 days](https://code.claude.com/docs/en/data-usage). For SDK-controlled runs, evaluate [SessionStore](https://code.claude.com/docs/en/agent-sdk/session-storage) to append and load raw records, including subagent transcripts. The message helper can return only the post-compaction chain. Detect mirror failures and deduplicate retried batches. Verify the integration can install the hook or supply a dedicated adapter. File checkpoints are separate.

### Recovery test

In an isolated profile, create a conversation, use tools, fork or delegate where supported, compact or manually prune context and save a draft. Restart once with the harness data present. Then remove only the test harness’s local copy or Freehand’s editable file and restart again.

1. Read the original discussion, including pre-compaction messages, and recover the draft without starting the harness.
2. Try native restoration from Char’s archive. Verify the next exchange uses the restored context and new activity is archived. Repeat with a failed archive write and confirm the gap is visible.
3. If native recovery fails, keep the original readable. Offer a linked new session with user-approved context and clearly identify what will be carried over. Never silently substitute a summary for a restored session.

An archive can preserve conversation history without restoring a working tree, external services or running processes. Report those limits for each harness.

## Work can arrive without a window

A person submitting a draft is one source of work. Schedules, webhooks, local MCP servers, filesystem watchers, applications and other agents can all produce events. Plugins understand each source. The runtime owns acceptance, authorization and delivery. An event supplies data. Authority comes from the user’s grants and policy.

**Build now.** Give each submission a source, stable delivery ID, target and authorized payload or reference. Persist pending delivery before dispatch. Deduplicate by source and delivery ID across restarts. Keep human drafts separate. Test with a synthetic source that can wake a dormant session through the same path used by the CLI.

Track delivery separately from execution. A queued submission can be accepted, rejected or left uncertain. Record completion, failure or cancellation only when the harness gives enough information to associate work with the submission. Reuse an idempotency key where supported. If a disconnect leaves acceptance uncertain, reconcile before retrying. Ask before repeating work that may have had side effects.

**Design for later.** A durable subscription outlives the source plugin instance, agent process and UI. It matches an event, selects a target and sets limits, permissions and a policy for busy sessions. It can resume a session, create one per event, route by a key such as a PR number, notify active work or invoke a command without inference. Queue by default. Allow explicit policies to steer, combine or discard obsolete events. Pause when a required integration or grant is missing.

For example, a CI failure for PR 42 wakes the assigned agent, restores the PR’s session, delivers the failed check and requests investigation. A duplicate webhook should produce one delivery. If the harness needs approval, surface the request and wait. Keep the event’s origin visible even when the adapter must translate it into an ACP prompt. An open session, continuous polling by a model and a running GUI are unnecessary for this design.

A future background service or remote runtime must be reachable to accept work while the desktop is closed. An offline machine needs an upstream queue or relay for reliable webhooks. The embedded runtime alone makes no promise of receiving events while stopped.

## Deliberately later

- **Dictation.** Bind dictation to the originating session, recording and insertion point. Commit the transcript into the draft for review. If the insertion point is stale, offer the text for manual insertion. Only a separate submission sends it. [Dictation example](../0001-extensible-workspaces/examples/dictation.md)

- **Automation infrastructure.** Beyond a schedule on the owning host, defer managed cloud provisioning, webhook endpoints, MCP listeners and subscription management. Keep delegation, shared boards, teams and long-lived responsibilities such as maintaining a site in plugins.
- **Additional experiences.** Prove the boundary with a radically different second UI. Defer mobile, generalized layouts, rich attachment workflows and specialized viewers until a concrete use calls for them.
- **Extension distribution.** Dynamic installation, the public plugin SDK, React rendering, external native workspaces, shared GPU surfaces, hot reload, customization agents and managed profiles follow [ADR 0001](../0001-extensible-workspaces/README.md).
- **ACP and Claude Code.** Add a Rust ACP client for agents that speak ACP directly. Negotiate v1 or [v2 Preview](https://agentclientprotocol.com/protocol/v2/migration) and test [prompt acceptance](https://agentclientprotocol.com/protocol/v2/prompt-lifecycle) and [history replay](https://agentclientprotocol.com/protocol/v2/session-setup). Evaluate Claude Code separately, including whether it can meet the dependency and archive requirements.

The cost of this design is maintaining both a common history and harness-specific recovery paths. Test those paths whenever an adapter or archive format changes. Keep the application API small enough that a second client can use it without inheriting the first client’s layout or workflow.

### A minimal Freehand harness

Use [Microsoft FreeHand’s loop](https://github.com/microsoft/FreeHand/blob/3a712af82a5a0f3f7097563b7dceae0489e2ed9e/src/freehand/runtime/agent.py) as a design reference. Implement Char’s version independently in Rust. Keep one configurable inference connection and model to start. The choice of inference provider is open. The plugin owns the model request format. Keep it out of core.

1. Take pending text in arrival order, build the request from the current working context and stream the reply.
2. **Bash is the only tool.** Run authorized commands in the selected working directory, one at a time. Respect Char’s grants, approvals and cancellation. Return exit status and bounded output, with a reference to longer output. A tool failure is information the model can act on.
3. Give the model a session-local file it can edit through Bash to shorten or reorganize its working context. Report context usage so it can decide what to retain. Validate an edit before adopting it. Keep the previous valid context if the edit is malformed or rejected. Preserve tool results and messages that arrived after the file was written.
4. Apply steering at the next model call. If input arrives during the final reply, start another call. Stop interrupts active work separately. A completed reply with no tool calls and no pending input leaves the session idle.

Context edits affect future inference only. Keep the original timeline and grants outside the editable file. Never interpret a tool call in that file as a new execution request. Verify with a scripted model that an edit made during a command preserves a concurrent correction exactly once, including after restart. Defer attachments, extra tools, automatic summarization and provider-specific live steering.
