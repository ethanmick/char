# Compose the supplied interface

[Architecture decision](../README.md) · [All examples](README.md)

## One plugin across multiple surfaces

The `com.acme.assistant` package owns a Chat workspace and one New Chat command. Three independently configurable contributions point to that command. A person can use ⌘K from any workspace, including before they first open Chat.

```json
{
  "id": "com.acme.assistant",
  "version": "1.0.0",
  "requires": { "hostApi": "^1.0" },
  "entries": [
    { "id": "view", "runtime": "react", "path": "chat.jsx" },
    { "id": "create", "runtime": "service", "path": "new-chat.ts" }
  ],
  "contributes": [
    { "id": "workspace", "slot": "navigation.rail", "title": "Chat",
      "icon": "message", "entry": "view", "activate": "onOpen" },
    { "id": "chat.new", "slot": "commands", "title": "New Chat",
      "icon": "plus", "entry": "create", "activate": "onInvoke",
      "enabledWhen": "sessions.canCreate" },
    { "id": "new.button", "slot": "sidebar.actions", "within": "workspace",
      "command": "chat.new" },
    { "id": "new.palette", "slot": "command.palette", "command": "chat.new" },
    { "id": "new.shortcut", "slot": "keybindings", "keys": "Mod+N",
      "command": "chat.new" }
  ],
  "permissions": ["sessions.metadata", "sessions.create", "workspaces.open"]
}
```

The rail entry loads `chat.jsx`. The workspace supplies its sidebar and main view using shared native components. The host fills the sidebar slot with contributions scoped to this workspace. The global palette and shortcut remain independent of whether the sidebar is mounted.

```jsx
import React from "react";
import { Workspace, Sidebar, Slot, SessionTree, Conversation, Text } from "@host/ui";

export default function Chat({ api }) {
  return (
    <Workspace title="Chat">
      <Sidebar>
        <Slot name="sidebar.actions" />
        <SessionTree />
      </Sidebar>
      {api.selected
        ? <Conversation session={api.selected} />
        : <Text>Choose a session or start a new chat.</Text>}
    </Workspace>
  );
}
```

The command entry loads `new-chat.ts`. The host passes the same authorized context to the handler regardless of which placement invoked it.

```ts
import type { Host } from "@host/sdk";

export default async function newChat(app: Host) {
  const session = await app.sessions.create();
  await app.workspaces.open("workspace", { session: session.id });
}
```

A different package can place the same command in its own context menu. It gives the placement its own local ID and uses the original command's full ID. No second handler is needed.

```json
{
  "id": "new.from-review",
  "slot": "session.context-menu",
  "command": "com.acme.assistant#chat.new"
}
```

To hide only the sidebar button, save this profile patch.

```json
{ "hide": ["com.acme.assistant#new.button"] }
```

**Verify** by opening ⌘K in another workspace. Choose New Chat and confirm one new session opens in Chat. Hide the sidebar button and repeat with the shortcut. Disable the package and verify the context menu placement becomes unavailable, even if a different plugin also has a command called `chat.new`.

## A first-party composer

The bundled `org.example.core.composer` package uses the same public components as a third party. Native controls handle editing and invoke application commands for submission, steering, approval and stop.

```jsx
import React from "react";
import {
  Composer, MessageEditor, Toolbar, Slot, Spacer, SendButton,
  WorktreePicker, ModelPicker
} from "@host/ui";

export function StandardComposer({ session }) {
  return (
    <Composer session={session}>
      <Slot name="composer.above" />
      <MessageEditor />
      <Toolbar>
        <Slot name="composer.leading" />
        <Spacer />
        <Slot name="composer.trailing" />
        <SendButton />
      </Toolbar>
      <Slot name="composer.below" />
    </Composer>
  );
}

export function activate(app) {
  app.contribute("composer.leading", {
    id: "worktree", component: WorktreePicker
  });
  app.contribute("composer.leading", {
    id: "model", after: "worktree", component: ModelPicker
  });
}
```

## A third-party button and sidebar decoration

The `org.example.team.tickets` package contributes both items. The ticket button invokes the plugin's registered command. That command opens the ticket chooser and asks the host to append the selected reference to the active draft. The icon uses provider metadata already supplied to the row.

```jsx
import React from "react";
import { ProviderIcon } from "@host/ui";

function Badge({ session }) {
  return <ProviderIcon provider={session.provider} />;
}

export function activate(app) {
  app.contribute("composer.leading", {
    id: "attach", after: "org.example.core.composer#attachments", command: "tickets.choose"
  });
  app.contribute("sidebar.session.leading", {
    id: "badges.provider", component: Badge
  });
}
```

## A different hierarchy, using the existing tree

The same package can register additional options. The user selects it in **Group by**. The ticket integration supplies stable IDs and display names through an authorized metadata service. The host can maintain this grouping incrementally. A grouping callback must not issue a network query per row.

```ts
import type { Host } from "@host/sdk";

export function activate(app: Host) {
  app.contribute("sessions.grouping", {
    id: "tickets.group",
    title: "Ticket",
    group(session) {
      const ticket = session.metadata.ticket;
      return ticket
        ? { id: ticket.id, title: ticket.title }
        : { id: "tickets.unassigned", title: "Unassigned" };
    }
  });
  app.contribute("sessions.hierarchy", {
    id: "threads.nested",
    title: "Parent session",
    parent: session => session.relationships.parentId ?? null
  });
}
```

## When a slot is too small

A wrapper can add a second line while preserving the inherited row's selection, status and menu. Keep the inherited row unchanged when ticket metadata is absent.

```jsx
import React from "react";
import { Hint, Sidebar, SessionTree, Slot } from "@host/ui";

export function TicketRow({ Inherited, ...props }) {
  const ticket = props.session.metadata.ticket;
  if (!ticket) return <Inherited {...props} />;
  return <Inherited {...props} subtitle={<Hint>{ticket.title}</Hint>} />;
}

export function CustomSidebar() {
  return (
    <Sidebar>
      <Slot name="sidebar.pinned" />
      <SessionTree />
      <Slot name="sidebar.footer" />
    </Sidebar>
  );
}

export function activate(app) {
  app.contribute("sidebar.session.row", { id: "tickets.row", mode: "wrap", component: TicketRow });
  app.contribute("workspace.sidebar", { id: "tickets.sidebar", component: CustomSidebar });
}
```

The wrapper and full sidebar are independent choices. A complete replacement can still reuse the native tree. A plugin with a different navigation model can instead supply its own view.

**Verify** by selecting a session, adding the icon and changing grouping. The same session, draft, unread state and context menu should survive. Removing the decoration must leave grouping unchanged.
