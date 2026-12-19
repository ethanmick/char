# JavaScript, JSX and TSX

[Architecture decision](../README.md) · [All examples](README.md)

## A pure JavaScript view

Use a synchronous view when the host already knows how to handle every action. The host supplies the session summaries and a persistent JSON object. A set action merges the specified top-level keys and requests a fresh render.

```js
function render({ sessions, data }) {
  const running = data.running ?? false;
  return {
    title: "Activity",
    sidebar: [
      { text: running ? "Show all" : "Running only", set: { running: !running } },
      ...sessions.filter(s => !running || s.busy)
        .map(s => ({ text: s.title, session: s.id }))
    ]
  };
}
```

## JSX with a reusable component

Use standard React when a control needs a callback, keyed identity or local state. The child receives a stable session ID. Wrapping the shared conversation in a new layout leaves token handling and native input in the host.

```jsx
import React, { useState } from "react";
import { Workspace, Tab, Button, Conversation, ModelPicker } from "@host/ui";

function Controls({ session }) {
  const [open, setOpen] = useState(false);
  return <>
    <Button onClick={() => setOpen(v => !v)}>Model settings</Button>
    {open && <ModelPicker session={session} />}
  </>;
}

export default function Chat({ api }) {
  return (
    <Workspace title="Chat">
      <Tab title="Conversation">
        {api.selected && <Controls key={api.selected} session={api.selected} />}
        {api.selected && <Conversation session={api.selected} />}
      </Tab>
    </Workspace>
  );
}
```

## TSX with persistent state and a relational database

Save this as the review.tsx entry in the [sample manifest](README.md). The store preference belongs to the workspace. Rows belong to individual sessions within the plugin's private database. The SDK injects the host context into the root. Descendants can also obtain it with `useHost()`.

```tsx
import React from "react";
import { Workspace, Tab, Button, Text, useQuery, useStore } from "@host/ui";
import type { Host } from "@host/sdk";

export const schema = [
  "CREATE TABLE reviews (session TEXT PRIMARY KEY, done INTEGER NOT NULL)"
];

function Review({ api, id }: { api: Host; id: string }) {
  const [show, setShow] = useStore("showStatus", true);
  const rows = useQuery<{ done: number }>(
    "SELECT done FROM reviews WHERE session = ?", [id]
  );
  const done = rows[0]?.done === 1;

  function toggle() {
    api.db.run(
      "INSERT INTO reviews VALUES (?, ?) ON CONFLICT(session) DO UPDATE SET done = excluded.done",
      [id, done ? 0 : 1]
    );
  }

  return <>
    {show && <Text>{done ? "Reviewed" : "Needs review"}</Text>}
    <Button onClick={toggle}>{done ? "Reopen" : "Mark reviewed"}</Button>
    <Button onClick={() => setShow(v => !v)}>{show ? "Hide status" : "Show status"}</Button>
  </>;
}

export default function App({ api }: { api: Host }) {
  return (
    <Workspace title="Review">
      <Tab title="Status">
        {api.selected
          ? <Review key={api.selected} api={api} id={api.selected} />
          : <Text>Open a session to review it.</Text>}
      </Tab>
    </Workspace>
  );
}
```

Append migration strings as the schema evolves. Use bound parameters and bounded queries. Reserve state setters and writes for actions. Use a background service for network or CPU work.

**Verify** by marking one session reviewed, hiding status, switching sessions and relaunching. The filter persists across the workspace. Only the first session is reviewed. A new mount resets the JSX component's local expansion state.
