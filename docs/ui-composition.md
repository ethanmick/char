# Composing the desktop UI

Start with [the shipped Chat workspace](../plugins/workspaces/chat/src/Chat.tsx)
and [the installed host commands](../README.md#customize-the-desktop-workspace).
Run `make ui-inspect` to see the active profile, SDK version, regions, commands,
parts, slots, shortcuts and plugin manifests. Use `make ui-types` for current
declarations. Examples in ADR 0001 also explore future APIs. This guide covers
the desktop SDK shipped here.

## Choose the smallest customization

| Goal | Change |
| --- | --- |
| Hide or move one control | Add a placement override in `ui/profile.json`. |
| Add a button or a badge | Register a contribution to a slot. Other contributions stay in place. |
| Wrap a row | Supply a part with `mode: "wrap"` and render `Inherited` with its props. |
| Replace a feature | Provide a part and select its full ID in `replace`. |
| Change organization | Give `ChatSidebar` grouping, sorting, filtering or hierarchy functions. |
| Change a whole region | Run `make ui-init VIEW=Header` or choose another entry. Save to reload. |
| Rebuild the workspace | Edit `Chat.tsx`. Arrange independent `Region` mounts, or compose public controls directly. |

Local files live in `$CHAR_HOME/ui`, usually `~/.char/ui`. Use only trusted
plugins. The desktop worker is a crash boundary. All plugins contributing to
one region run together with access to that region's view model. Local code
does not have Node, DOM, ambient network, filesystem or arbitrary package
imports. A workspace edit can change controls associated with real sessions.
Use an isolated profile for experiments. Keep private information out of
plugin files and preferences.

### Install a local plugin

Create `ui/plugins/tasks/plugin.json` in the profile. The directory name is
for your convenience. The manifest ID is the package identity. Reserve
`local.*` for bundled packages. Use lowercase letters, digits and hyphens in
each dot-separated ID segment.

```json
{
  "id": "org.example.tasks",
  "sdk": 1,
  "commands": [
    {"id":"ticket", "command":"local.chat#prompt", "target":"TASK-1 ", "title":"Add ticket"}
  ],
  "shortcuts": [{"key":"Mod+J", "command":"ticket"}],
  "contributes": [
    {"id":"attach", "region":"Composer", "slot":"composer.leading", "command":"ticket", "after":"local.chat#folder"},
    {"id":"badge", "region":"Sidebar", "slot":"sidebar.session.trailing", "entry":"Badge.tsx"},
    {"id":"group", "region":"Sidebar", "part":"sidebar.groupBy", "entry":"project.ts"},
    {"id":"wrap", "region":"Sidebar", "part":"sidebar.SessionRow", "mode":"wrap", "entry":"Row.tsx"}
  ]
}
```

Place the following modules beside the manifest. Save the manifest last if
the application is already running. Relative imports such as
`import { label } from "./shared/label"` resolve within that package. Use
literal import paths with `.tsx`, `.ts`, `.jsx` or `.js`, or omit the extension.
Use regular files. The loader rejects symlinks, parent traversal outside the
package and modules larger than 512 KiB. A package can supply up to 2 MiB of
source to a region and the serialized region bundle is bounded at 4 MiB.

```tsx
// Badge.tsx
import React from "react";
import { Text, type Session } from "@char/ui";
export default function Badge({ session }: { session: Session }) {
  return session.activity === "working" ? <Text size={11}>Live</Text> : null;
}
```

```ts
// project.ts
import type { Session } from "@char/ui";
export default (session: Session) => session.project;
```

```tsx
// Row.tsx
import React from "react";
import { Icon, type SessionRowProps } from "@char/ui";
type Props = SessionRowProps & { Inherited: React.ComponentType<SessionRowProps> };
export default function Entry({ Inherited, ...props }: Props) {
  return <Inherited {...props} leading={<Icon name="terminal" />} />;
}
```

Test by clicking **Add ticket** or pressing ⌘J. Both append the same text to
the draft. Send remains a separate action. The badge and wrapper are already
active. The project grouping implementation becomes active only when selected.

### Change the profile

Merge the following settings into `ui/profile.json`. This moves the ticket
button, hides the harness label and selects project grouping.

```json
{
  "hide": ["local.chat#harness", "local.chat#separator"],
  "place": [
    {"id":"org.example.tasks#attach", "slot":"composer.trailing", "before":"local.chat#send"}
  ],
  "replace": {"sidebar.groupBy":"org.example.tasks#group"}
}
```

- IDs in a profile are fully qualified. A local ID in a manifest such as
  `ticket` resolves within its package. Cross-package references must use the
  full ID. Missing references remain dormant. Remove one override to inherit
  the current default without touching any other customization.
- Hide a button to leave its shortcut available. Add `"disabled":
  ["org.example.tasks"]` to withdraw the whole plugin, including its shortcuts.
  Re-enable by removing that ID. Its preferences and overrides survive.
- A slot can have multiple placements. Set `order` or use `before` and `after`.
  Explicit profile order among moved entries takes precedence over hints.
  Missing anchors drop out, ties use full IDs and cycles break deterministically.
  Move entries within their mounted region. The bundled toolbar shares defaults
  across `composer.leading`, `composer.setup` and `composer.trailing`.
- Command definitions bind a title and optional target to a native command.
  Use a qualified command in `Pressable` or `Button`. Use local callbacks for
  synchronous component interactions. The host rechecks native actions at
  dispatch. Personal `shortcuts` use the same shape as the manifest array and
  win over package defaults. Bind with `Mod+J`, `Mod+Shift+J`, `Ctrl+J` or
  `Ctrl+Shift+J`. Avoid system and recovery shortcuts.
- Use `<Slot name="org.example.tasks#actions" session={session} />` in your
  own component to accept contributions from other plugins. Slots pass their
  extra props to each contributor. A `Part` instead takes `name` and `fallback`.
  A wrapper receives the next implementation as `Inherited`. Calling the part
  resolver again from inside its wrapper would recurse.

For example, move `local.worktree#setup` to `composer.above` using `place`.
Hide both `local.chat#harness` and `local.chat#separator` to remove the
main harness label. To add a branch label beside the setup controls, wrap
`worktree.Mode` in the Composer region. Render `Inherited` and a `Text`
in a `Row`. Read `useRegion().worktree?.currentBranch` for the branch at
session open. Omit the label if detached or unavailable. The `current`
field is the HEAD selection ID, and `value` is the selected base or Local.

The [Freehand UI manifest](../plugins/harnesses/freehand/ui/plugin.json)
places `local.freehand#settings` in `composer.below`. Move or hide that row
independently of `local.freehand#menu`, which wraps `composer.Harness` to
append actions to the runtime’s harness choices. A harness menu wrapper
passes the updated `options` and `help` to `Inherited`. Disabling
`local.freehand` in the UI profile removes both contributions and leaves
the runtime harness installed.

Older Composer exports inherit these controls through `HarnessLabel` and
`composer.below`. The Composer region now provides `harnessChoices` and
`freehand` (local connection and billing status) through `useRegion()`.
Custom views reading `session.chooseHarness`, `session.freehandSettings`,
`session.connected` or `session.billing` should use those region fields
instead. The old optional fields are no longer populated.

### Regions and native controls

Each region has a separate retained React tree, worker and callback generation.
The host stages changed sources in a new worker. A rejected edit leaves a
working instance in place. A failed callback falls back to the bundled view.
Repair the source and save it, or run `make ui-restore VIEW=Header` to
archive only that file. Launch with `CHAR_SAFE=1` to bypass local customization.

| Root | Public extension points |
| --- | --- |
| [Chat](../plugins/workspaces/chat/src/Chat.tsx) | Workspace layout, additional panels, `workspace.inspector` and [comparison views](../packages/ui/Compare.tsx). |
| [Customize](../plugins/workspaces/chat/src/Customize.tsx) | Floating chat with its own `customize.Welcome` and `customize.Editor` parts, plus `customize.prompts`, `customize.tools` and `customize.actions` slots. |
| [Sidebar](../plugins/workspaces/chat/src/Sidebar.tsx) | Parts, session organization, host rows, actions, pinning, accessories and footer. |
| [Header](../plugins/workspaces/chat/src/Header.tsx) | `header.Title`, `header.actions` and `local.chat#archive`. |
| [Welcome](../plugins/workspaces/chat/src/Welcome.tsx) | `welcome.Greeting`, `welcome.prompts` and `Prompt` to add text to a draft. |
| [Composer](../plugins/workspaces/chat/src/Composer.tsx) | Replace editor surroundings, toolbar or session states, contribute above, below, to attachments or the toolbar. The [Git plugin](../plugins/session/worktree/ui/Desktop.tsx) supplies `local.worktree#setup`. |
| [Conversation](../plugins/workspaces/chat/src/Conversation.tsx) | [Message renderers, Markdown, plain text, highlights, filtering, rollups and grouping](conversation-plugins.md). |
| [Notices](../plugins/workspaces/chat/src/Notices.tsx) | Add contextual controls to `notices.before` and `notices.after` around native diagnostics and approval decisions. |

Choose **Char → Customize…** for the floating window. It shares the profile,
plugins, shortcuts, Sidebar, Conversation and Notices with the main window.
Target `"region":"Customize"` to add controls to the panel only. Its editor
is independent of the main Composer. Hide a suggested prompt by adding
`local.chat#customize.harness` or `local.chat#customize.group` to `hide`.
Use short labels or icon buttons in `customize.actions` so the title fits
at minimum width. Use `ui show Customize`, `ui init Customize` and `ui restore Customize`
to inspect, override and recover its layout.

An entry can be replaced or wrapped by its region name, for example
`"region":"Header", "part":"Header"`. The sidebar entry returns one
`Sidebar`. Other entries can return a fragment. A view can consume
`useRegion()` for metadata and `useSelectedSession()` for the current
selection. The session catalog belongs to Chat, Customize and Sidebar. Message content,
private drafts, focus, native menus and selection remain in the client.
The iPhone [setup contribution](iphone-plugins.md) has a smaller, separate
surface. The host does not run desktop plugin directories on a phone.

### Bind a second editor

Omit the session to follow navigation in the main workspace. To work in a
different chat, pass a session from `useRegion().sessions` to both controls.
The following panel belongs inside a `Workspace` in `Chat.tsx`.

```tsx
import React from "react";
import {
  Main, Conversation, Composer, MessageEditor, Toolbar,
  Spacer, StopButton, SendButton, type Session,
} from "@char/ui";

function Panel({ session }: { session: Session }) {
  return <Main px={18} pt={52} pb={20}>
    <Conversation session={session} format="plain" />
    <Composer session={session}>
      <MessageEditor />
      <Toolbar><Spacer /><StopButton /><SendButton /></Toolbar>
    </Composer>
  </Main>;
}
```

Each explicit timeline gets its own observation, copy feedback, expansion
and scroll state. Use one explicit editor per session. Editing keeps the
runtime's draft version checks. The last focused editor determines which
reply Escape stops after leaving the field. An idle editor never redirects
Stop to another session. Observer connections also receive the owning
runtime's session catalog, so a large dashboard should start with summaries
and mount only the timelines it needs.

Move the Sidebar region after Main in `Chat.tsx` to put the drawer and
toggle on the right. `compact` tracks available window width. Use
`sidebarVisible` to test whether the sidebar occupies space beside the chat.
See the [comparison workspace](../packages/ui/Compare.tsx) for independent
menus and two presentations of a single session.

### Remember presentation choices

`useStore` persists JSON values in the profile, scoped by package. Set a key
only from a synchronous user action. Set it to `null` to restore its default.
Changes reach other mounted regions on the next profile check. Use React
state for transient interactions and `preferenceKey` for separate sidebar
lists. The entire preference store is limited to 1 MiB. Never save secrets.

```tsx
import React from "react";
import { ChatSidebar, Toggle, useStore, type SidebarProps } from "@char/ui";

function Filter() {
  const [active, setActive] = useStore("active", false);
  return <Toggle label="Running only" value={active} onChange={setActive} />;
}

export default function Sidebar(props: SidebarProps) {
  const [active] = useStore("active", false);
  return <ChatSidebar {...props} groupBy="project" sortBy="recent" pinnable
    filter={session => !active || session.activity === "working"}
    parts={{ Heading: Filter }} />;
}
```

For a filter that must remain available when the archive switch replaces the
heading, contribute it to `sidebar.actions` instead. Keep a plugin's filter and
matching predicate in the same package.

## Sidebar customization

| Goal | Public API |
|---|---|
| Change just the icon or status | Supply `parts.Leading` or `parts.Trailing`. Each gets `{ session }`. Use `session.harness` for a harness-specific glyph. |
| Add a second line | Wrap the exported `SessionRow`, pass `subtitle`, and reserve a taller `rowHeight` on `ChatSidebar`. |
| Add or hide a control | Wrap a part such as `Footer` or return `null`. Use `useSidebar()` to read current hosts, query, picker and archive state. |
| Regroup sessions | Use `groupBy="project"` or supply a function returning a key or `{ id, title }`. Worktrees share the original project ID. The [grouped example](../packages/ui/Grouped.tsx) replaces the whole list for custom sections. |
| Change ordering | Use `sortBy="recent"`, `"created"`, `"title"` or a comparator. Supply `parentOf` for nested rows. Missing edges and cycles leave rows visible. |
| Organize through a plugin | Register a filter function at `sidebar.filter` or select a replacement for `sidebar.groupBy`, `sidebar.sortBy` or `sidebar.parentOf`. |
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
  clear button. Keep a single editor in the tree for ⌘F.
- `FolderButton` in the composer opens the native runtime and folder popover.
  The `folder` command also opens it from custom views. The sidebar no longer
  receives folder lists or picker state.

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
CHAR_BENCH_JSON=1 make -s bench-sidebar SIZES="100 1000 5000" > /tmp/char-ui-runtime.jsonl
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
`char_ui_runtime::worker_main()` from the release build. The benchmark target normally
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

## How to catch regressions

- **Every test run.** `make test-sidebar` and `make test` check patch shape, keyed
  moves, decoration reads and offscreen updates. Preserve the native draft test and
  desktop live-reload test. The [cross-region test](../apps/desktop/tests/contributions.rs)
  covers shared preferences, profile changes and native command aliases.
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
