import React from "react";

// Message templates are pure TSX, evaluated on structural changes only. They
// bind to the native item by ID. No text, tokens or tool output go through JS.
export function conversationComponents(ui) {
  const Native = "Conversation";
  const MessageBody = "MessageBody",
    CopyMessage = "CopyMessage",
    ToolRow = "ToolRow",
    ToolOutput = "ToolOutput",
    ToolCommand = "ToolCommand";
  const GroupToggle = "GroupToggle",
    HistoryLoader = "HistoryLoader",
    WorkingIndicator = "WorkingIndicator";
  const PlainText = (props) => <MessageBody {...props} format="plain" />;
  const MarkdownBody = (props) => <MessageBody {...props} format="markdown" />;
  const UserMessage = ({ highlights }) => <PlainText bubble highlights={highlights} />;
  const SteeringMessage = UserMessage;
  const AssistantMessage = ({ highlights, Body, Actions, item }) => (
    <>
      <Body item={item} highlights={highlights} />
      <Actions item={item} />
    </>
  );
  const StatusMessage = () => <PlainText size={13} color="muted" />;
  const ToolCall = () => <ToolRow />;
  const MessageActions = () => <CopyMessage />;
  const ToolGroup = ({ items }) => <GroupToggle label={items.length + " tool calls"} />;
  const MessageGroup = ({ items, group }) => <GroupToggle label={group + " · " + items.length} />;
  const defaults = {
    UserMessage,
    SteeringMessage,
    AssistantMessage,
    ToolCall,
    ToolGroup,
    MessageGroup,
    StatusMessage,
    MessageActions,
    WorkingIndicator,
    HistoryLoader,
    AssistantBody: MarkdownBody,
  };

  // Restrict templates to native bindings and layout. The host independently
  // bounds labels, nesting and styles, and only binds the current row.
  function template(element, depth = 0) {
    if (depth > 24) throw Error("Message template nesting limit");
    const nested = (child) => template(child, depth + 1);
    if (element == null || typeof element === "boolean") return [];
    if (Array.isArray(element)) return element.flatMap(nested);
    if (!React.isValidElement(element)) throw Error("Expected a message component");
    const { type, props } = element;
    if (typeof type === "function") return nested(type(props));
    if (type === React.Fragment) return nested(props.children);
    const { children, item, ...style } = props;
    if (type === "Box") return [{ type, ...style, children: nested(children) }];
    if (type === "Text") return [{ type, ...style, text: String(children) }];
    if (
      ![
        MessageBody,
        CopyMessage,
        ToolOutput,
        ToolCommand,
        ToolRow,
        GroupToggle,
        HistoryLoader,
        WorkingIndicator,
      ].includes(type)
    )
      throw Error("Unsupported message component");
    return [{ type, ...style }];
  }

  const partsByKind = {
    user: "UserMessage",
    steering: "SteeringMessage",
    assistant: "AssistantMessage",
    tool: "ToolCall",
  };
  const noGroup = () => null;
  const defaultRollup = (item) => !item.superseded;
  function build(items, options, session) {
    const parts = {};
    for (const [name, fallback] of Object.entries(defaults)) {
      const slot = "conversation." + name.charAt(0).toLowerCase() + name.slice(1);
      parts[name] = options.parts?.[name] ?? ui.resolveTemplate(slot, fallback);
    }
    const Body =
      options.format === "plain"
        ? PlainText
        : options.format === "markdown"
          ? MarkdownBody
          : parts.AssistantBody;
    const Actions = parts.MessageActions;
    const filters = ui.contributions("conversation.filter");
    const markers = ui.contributions("conversation.highlights");
    const groupBy = options.groupBy ?? ui.resolveTemplate("conversation.groupBy", noGroup);
    const rollup = options.rollup ?? ui.resolveTemplate("conversation.rollup", defaultRollup);
    const rows = {};
    let previous;
    const groups = [];
    for (const item of items) {
      if (
        !rollup(item) ||
        options.filter?.(item) === false ||
        filters.some((entry) => !entry.component(item))
      ) {
        rows[item.id] = null;
        continue;
      }
      const Part = parts[partsByKind[item.kind] ?? "StatusMessage"];
      const highlights = [options.highlights?.(item) ?? [], ...markers.map((m) => m.component(item))].flat();
      const body = template(<Part {...{ Body, Actions, highlights, item }} />);
      if (!body.length) {
        rows[item.id] = null;
        continue;
      }
      const row = (rows[item.id] = { body });
      const group = groupBy(item);
      if (group == null) {
        previous = null;
        continue;
      }
      if (!previous || group !== previous.group || previous.items[0].turn !== item.turn) {
        previous = { group, items: [] };
        groups.push(previous);
      }
      previous.items.push(item);
    }
    for (const { group, items } of groups) {
      if (items.length < 2) continue;
      const Part = items.every((item) => item.kind === "tool") ? parts.ToolGroup : parts.MessageGroup;
      const header = template(<Part items={items} group={String(group)} />);
      if (!header.length) continue;
      const first = items[0].id;
      rows[first].header = header;
      for (const item of items) rows[item.id].group = first;
    }
    return {
      rows,
      session,
      // Only the built-in policy can be applied synchronously to new tool events.
      nativeTools: parts.ToolCall === ToolCall && groupBy === noGroup &&
        rollup === defaultRollup && !options.filter && filters.length === 0,
      gap: options.gap,
      history: template(<parts.HistoryLoader />),
      working: template(<parts.WorkingIndicator />),
    };
  }
  function Conversation({ session, ...options }) {
    const region = ui.useRegion();
    const explicit = session?.id ?? session;
    const id = explicit ?? region.session?.id;
    // Different placements may have paged different ranges of the same session.
    const placement = React.useId();
    const history = region.histories?.[placement];
    const items = explicit == null ? region.items : history?.session === id ? history.items : undefined;
    const presentation = React.useMemo(
      () => build(items ?? [], options, id),
      [
        items,
        id,
        options.gap,
        options.parts,
        options.format,
        options.filter,
        options.rollup,
        options.groupBy,
        options.highlights,
      ],
    );
    return <Native placement={placement} session={explicit} presentation={presentation} />;
  }
  return {
    Conversation,
    ...defaults,
    MessageBody,
    PlainText,
    MarkdownBody,
    CopyMessage,
    ToolOutput,
    ToolRow,
    ToolCommand,
    GroupToggle,
  };
}
