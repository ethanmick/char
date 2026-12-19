# Composing the desktop UI

The desktop sidebar implements the first part of [ADR 0001](adr/0001-extensible-workspaces/README.md).
The other desktop regions still use native Rust views. Start with the
[profile example](../README.md#customize-the-desktop-sidebar). A profile can
override one part without copying any of the default layout.

## Choosing a customization

| Goal | Public API |
|---|---|
| Change just the icon or status | Supply `parts.Leading` or `parts.Trailing`. Each gets `{ session }`. Use `session.harness` for a harness-specific glyph. |
| Add a second line | Wrap the exported `SessionRow`, pass `subtitle`, and reserve a taller `rowHeight` on `ChatSidebar`. |
| Add or hide a control | Wrap a part such as `Footer` or return `null`. Use `useSidebar()` to read current hosts, query, picker and archive state. |
| Regroup sessions | Replace `SessionList`. The [grouped example](../packages/ui/Grouped.tsx) keeps the inherited picker, filters and footer. |
| Own the entire layout | Return one `Sidebar`. Compose the same public [components](../packages/ui/components.jsx) used by the default. |

### Building blocks

- `Box` defaults to a column. `Row`, `Column` and `Spacer` supply layout defaults.
  Set width, height, grow, gap, horizontal padding (`px`), top padding (`pt`),
  radius, border, center alignment and fill directly. Colors use the host theme.
- `Text` accepts a string, size, weight and theme color. `Icon` takes a named glyph,
  size and tint. See [the declarations](../packages/ui/ui.d.ts) for available values.
- `Pressable` accepts children and either a synchronous local callback or a typed
  host command. Give it an accessible label. The native select command can instead
  use its nested `SessionTitle` for the label and truncation help. Put secondary
  actions alongside a pressable so each has its own focus target. `Button` wraps a
  pressable and a text label.
- `ScrollView` works for small lists. Prefer `VirtualList` for catalogs. Supply
  `items`, a stable `itemKey`, `renderItem` and a fixed `rowHeight` including spacing
  (default 38, supported range 16–512 points). Ensure each row fits its allocation.
- `SearchInput` binds the actual native editor. `SearchField` adds its glyph and
  clear button. Keep a single editor in the tree for ⌘F. `WorkspacePicker` composes
  hosts, workspaces and folder commands. The remote folder browser and OS dialogs
  stay native.

A row replacement can dispense with the standard row entirely.

```tsx
import React from "react";
import {
  ChatSidebar, Pressable, SessionTitle, SessionStatus, Icon, useSelected,
  type SessionRowProps, type SidebarProps,
} from "@char/ui";

function Entry({ session, disabled }: SessionRowProps) {
  const active = useSelected(session.id);
  return (
    <Pressable command="select" target={session.id} disabled={disabled}
      active={active} fill={active ? "soft" : "rail"} gap={8} px={10}>
      <Icon name="folder" />
      <SessionTitle session={session} />
      <SessionStatus session={session} />
    </Pressable>
  );
}

export default function Profile(props: SidebarProps) {
  return <ChatSidebar {...props} parts={{ SessionRow: Entry }} />;
}
```

The host checks the session and connection again on selection, dismisses the drawer
and focuses the composer. `SessionTitle` resolves private saved draft previews in
Rune. The script sees only “Draft” and the result of a native search match.
Use `useSelected(id)` for a per-session subscription. Reading the whole sidebar
context inside every row will make all of them respond to context changes.

### List performance

The default and grouped lists initially mount up to 60 items. Rune owns scrolling.
It reports changes in blocks of 12 rows and requests more rows for taller windows.
The worker reserves the omitted height above and below the mounted range.
The supervisor coalesces consecutive requests for the same viewport. Native clicks
and callbacks keep their order. Rows that leave the range unmount, so keep any
state that must survive scrolling above the list, indexed by session ID.
A long jump can briefly expose empty space until the worker replies.

In a local release worker run after composition, 5,000 synthetic sessions mounted
257 native nodes in 18.3 ms. Selection took 0.35 / 0.37 ms and a visible rename took
1.63 / 1.65 ms (p50 / p95). The original sidebar mounted 5,006 nodes in 109.9 ms.
The headless desktop tests exercise an actual scroll into a 5,000-item list,
a wrapped row, native focus, live replacement, draft privacy and recovery.
The worker timings exclude layout and presentation. The full session summary
catalog still reaches the worker. Filtering and grouping can scan it.

## Baseline before composition (06f4db3)

The following measurements used the original native session row. The same commands now measure the composed components.

Run `make test-sidebar` for deterministic checks. Run the following on the same machine
and toolchain before and after a change. Save timings outside the checkout.

```sh
make bench-sidebar SIZES="100 1000 5000"
CHAR_BENCH_JSON=1 make -s bench-sidebar SIZES="100 1000 5000" > /tmp/char-sidebar.jsonl
```

The [benchmark](../packages/ui/bench.mjs) starts a fresh worker per case. It records
startup through TSX compilation, one mount, then 40 selections and 40 visible renames.
Times below are milliseconds from serializing a request to receiving a complete reply.
Each pair is p50 / p95. Bytes count the mount reply including its newline.

| Sessions | Layout | Mount | Nodes | Bytes | Select | Rename |
|---:|---|---:|---:|---:|---:|---:|
| 100 | Bundled | 2.5 | 106 | 20,191 | 0.27 / 0.35 | 0.58 / 0.62 |
| 100 | Composed | 5.1 | 402 | 46,058 | 0.25 / 0.30 | 1.96 / 2.07 |
| 100 | Memoized | 4.9 | 402 | 46,058 | 0.25 / 0.26 | 0.49 / 0.50 |
| 100 | Fixed range | 3.0 | 242 | 27,578 | 0.20 / 0.22 | 0.35 / 0.39 |
| 1,000 | Bundled | 20.9 | 1,006 | 202,110 | 1.68 / 2.38 | 4.50 / 4.75 |
| 1,000 | Composed | 45.1 | 4,002 | 472,918 | 1.51 / 1.53 | 18.74 / 20.68 |
| 1,000 | Memoized | 45.7 | 4,002 | 472,918 | 1.53 / 1.58 | 3.71 / 3.76 |
| 1,000 | Fixed range | 5.6 | 242 | 27,578 | 0.20 / 0.23 | 0.41 / 0.43 |
| 5,000 | Bundled | 109.9 | 5,006 | 1,026,110 | 8.11 / 8.21 | 22.84 / 23.31 |
| 5,000 | Composed | 231.1 | 20,002 | 2,417,428 | 7.07 / 8.41 | 100.07 / 105.56 |
| 5,000 | Memoized | 238.6 | 20,002 | 2,417,428 | 7.22 / 8.39 | 18.49 / 19.01 |
| 5,000 | Fixed range | 17.2 | 242 | 27,578 | 0.19 / 0.20 | 0.74 / 0.76 |

One local run on Apple Silicon with Rust 1.99.0, using a small launcher calling
`char_sidebar::worker_main()` from the release build. The benchmark target normally
launches the desktop binary's worker entry point. Startup was 23–26 ms in this run.
Timings vary by machine. The harness excludes Rust projection,
host queueing, native patch validation, layout, paint and presentation.

There is a hard limit as well. The adapter caps a tree at 32,768 nodes.
At 5,000 sessions, seven nodes per entry would already exceed it. The supervisor
also limits replies to 8 MiB and waits up to two seconds. The benchmark talks to the
worker directly, so a completed measurement alone cannot prove the host will accept
the result.

The [three experimental layouts](../packages/ui/bench-fixtures.mjs) wrap the existing
session control in a row with a folder icon and workspace text. They omit the bundled
sidebar's other controls and filtering. Compare **composed against memoized** to isolate
the effect of `React.memo`. Both produce identical trees and patches. A rename sends
one text operation in every case, yet at 1,000 sessions it evaluates 1,000 decorations
in one and only one in the other. Measuring patch bytes alone misses this regression.

**Memoization saves update work. It leaves mount cost intact.** The fixed-range case
adds a slice of the first 60 sessions to the memoized layout. It still receives the
full catalog. This estimates the benefit of bounding React work. It omits scrolling,
range changes and variable row heights. The remaining growth is worth profiling.
[The SDK](../packages/ui/index.js) currently rebuilds and filters an array on each
upsert, and [the projection](../plugins/workspaces/chat/src/sidebar.rs) scans the
thread list even for some single-session changes.

## Remaining desktop work

The current overrides are local to one sidebar file. Independent packages, a
contribution registry, persisted ordering, scoped permissions and multiple view
roots are future work. Extract the shared view contract before moving the header
and composer. Scope IDs and callbacks by view and generation, keep one stable
identity per placement, and test independent reload and failure. Reuse the same
commands from shortcuts and controls. Keep cancellation and recovery reachable
if a worker is slow or unavailable.

| Region today | TSX owns | Host retains |
|---|---|---|
| [Window and welcome view](../crates/ui-rune/src/view.rs) | Workspace layout, sidebar position, header, empty state | Window chrome, drag regions, responsive geometry, focus and fallback |
| [Composer](../crates/ui-rune/src/view.rs) | Toolbar, worktree and folder triggers, Send/Steer placement, status layouts | Editor and draft, popup menus, command availability, cancellation |
| [Conversation](../crates/ui-rune/src/shared.rs) | Session binding, message decorations, surrounding panels and actions | Stream, Markdown, selection, paging, scroll anchoring |
| [Notices and recovery](../crates/ui-rune/src/shared.rs) | Optional contextual help and placement around protected controls | Approval content and decisions, reachable Stop, diagnostics, safe mode |

## How to catch regressions

- **Every test run.** `make test-sidebar` and `make test` check patch shape, keyed
  moves, decoration reads and offscreen updates. Preserve the native draft test and
  desktop live-reload test. Add an assertion that a sidebar edit leaves the timeline
  and focused editor untouched as each new region moves over.
- **Every renderer change.** Compare the size matrix on the same release runner.
  Record several runs per revision, including hardware and toolchain. Establish
  normal variance before enforcing numeric timing thresholds. Track p95, mount bytes
  and node counts separately. A smaller patch can coexist with slower rendering.
- **Before shipping each region.** Instrument event receipt, projection, queue wait,
  worker, apply, layout and presentation with correlated IDs and no content. Measure
  input-to-present p50/p95/p99, missed frames, memory and backlog while typing,
  scrolling and streaming together. Check 60 Hz and 120 Hz frame intervals (16.7 ms
  and 8.3 ms). An asynchronous worker interval alone cannot establish frame rate.

| Symptom | Next experiment |
|---|---|
| Small patches, high worker time | Stable props, memoized decorations, keyed subscriptions and indexed ordering. Compare the same tree before and after. |
| Mount time or memory grows with the catalog | Bound mounted rows, then page summaries by snapshot if input size still dominates. |
| Search lags behind typing | Coalesce superseded query updates and bound the queue. Preserve commands and ordered mutations. Keep the editor local. |
| Scrolling waits for new rows | Increase measured overscan or use a native row template with bound values for common layouts. Compare fast flings and accessibility. |
| Worker is fast but frames drop | Profile native validation, cache invalidation, layout and paint. Keep streaming and editor updates out of unrelated regions. |
