# Composing conversation history

Run `make ui-init VIEW=Conversation` to edit the [shipped region](../plugins/workspaces/chat/src/Conversation.tsx). Use the [public types](../packages/ui/conversation.d.ts) and [default parts](../packages/ui/conversation.jsx) as references. The region is an ordinary React component. You can place controls around it, use state or bind a second conversation to another session. An omitted session follows the current selection. An explicit session binds an independent observer.

## Change how messages appear

This example groups adjacent tool calls, hides successful reads, moves copy above the response, highlights a phrase in both directions and uses the native plain text renderer for the response. Remove any one prop to inherit the default for that behavior.

```tsx
import React from "react";
import { Conversation, PlainText, Text, type MessageProps } from "@char/ui";

function Response({ item, Actions, Body, highlights }: MessageProps) {
  return <>
    <Actions item={item} />
    <Body item={item} highlights={highlights} />
    {item.durationMs != null && <Text size={12} color="muted">{item.durationMs + " ms"}</Text>}
  </>;
}

export default function History() {
  return <Conversation
    parts={{ AssistantMessage: Response, AssistantBody: PlainText }}
    groupBy={item => item.kind === "tool" ? "Activity" : null}
    filter={item => !(item.tool?.read && item.tool.phase === "completed")}
    highlights={() => ["TODO"]}
  />;
}
```

Message parts are pure, synchronous TSX templates. Compose them with fragments, `Row`, `Column`, `Box`, `Text`, other pure functions and the following bindings. Keep React hooks and interactive components in the containing region. The SDK evaluates templates when message metadata changes. Rune measures and mounts visible rows, updates streaming text, preserves selection, follows the bottom and handles button presses without a round trip to the plugin.

| Binding | Native behavior |
| --- | --- |
| `MarkdownBody` | Render streaming Markdown, including GFM tables, task lists and strikethrough. Configure `autolink`, `hardBreaks` and `htmlAsText`. |
| `PlainText` | Render literal selectable text. Both body types support `size`, `weight`, `color`, `highlights` and a `bubble` or `terminal` treatment. |
| `CopyMessage` | Copy the current message after streaming ends. |
| `ToolRow` | Default disclosure for a single tool. Rune renders the status, tool or shell name and one-line description, falling back to a shortened command. Opening the row shows the recorded input and output. |
| `ToolCommand`, `ToolOutput` | Show a monospace command or a disclosure for available output. Command output previews are limited to 4,096 characters plus a truncation marker. |
| `GroupToggle` | Expand or collapse the group. Include one in a custom group header. |
| `HistoryLoader`, `WorkingIndicator` | Request an earlier page and show ongoing work. |

New Codex calls retain textual input and output alongside the chat. Larger payloads are stored separately from the history preview and fetched in chunks when a `ToolRow` opens. Tool names, descriptions and details stay native. Older calls can only show data the runtime originally recorded. Embedded media is represented by its type.

Each template receives metadata. Message bodies, command contents, file paths, tool output and approval text stay native. The `highlights` callback returns case-sensitive literal phrases. Rune matches up to 16 phrases of up to 256 bytes and paints up to 256 matches per message.

The default `rollup` predicate hides tool starts paired with a terminal event for the same call ID in the same turn. Set `rollup={() => true}` to retain both events. Filters then decide which items remain. Equal non-null `groupBy` results on consecutive visible items within one turn create an expandable group. For example, `groupBy={item => item.kind === "assistant" ? "Agent" : null}` groups adjacent agent messages. Historical rows created before timing and structure were recorded may have no turn, timing or tool data. The old text remains readable.

## Distribute one change locally

To replace response rendering independently, create `ui/plugins/plain/plugin.json` in the profile.

```json
{
  "id": "org.example.plain",
  "sdk": 1,
  "contributes": [
    { "id": "body", "region": "Conversation", "part": "conversation.assistantBody", "entry": "Plain.tsx" }
  ]
}
```

In the same folder, create `Plain.tsx`.

```tsx
import { PlainText } from "@char/ui";
export default PlainText;
```

Merge the selection into `ui/profile.json`.

```json
{ "replace": { "conversation.assistantBody": "org.example.plain#body" } }
```

Remove the selection to inherit the shipped renderer again. Use `"mode": "wrap"` on a part to receive its current implementation as `Inherited`. For another part use the name from `MessageParts` with a lowercase initial after `conversation.`, for example `conversation.toolCall` or `conversation.messageActions`. The grouping and rollup predicates use `conversation.groupBy` and `conversation.rollup`. Independent filters and highlighters use additive slots `conversation.filter` and `conversation.highlights`, each with a default export accepting one item.

Run `cargo test --locked -p char-desktop --features scripted --test conversation` to exercise the native controls with simulated activity. The offline harness recognizes `tools` for command previews, `inspect tools` for long output, an MCP call and a failed command, and `messages` for two adjacent agent responses.
