declare module "@char/ui" {
  import type { ReactElement } from "react";
  export type ConversationItem = Readonly<{
    id: string;
    kind: "user" | "assistant" | "tool" | "steering" | "approval" | "decision" | "event" | "status";
    turn?: string;
    startedMs?: number;
    durationMs?: number;
    superseded?: boolean;
    tool?: Readonly<{
      callId: string;
      kind: "command" | "edit" | "mcp" | "search";
      phase: "running" | "completed" | "failed" | "interrupted";
      read: boolean;
      hasOutput: boolean;
      durationMs?: number;
      exitCode?: number;
    }>;
  }>;
  export type MessageProps = {
    item: ConversationItem;
    highlights: readonly string[];
    Actions: MessageParts["MessageActions"];
    Body: MessageParts["AssistantBody"];
  };
  export type GroupProps = { items: readonly ConversationItem[]; group: string };
  type Template<T = {}> = (props: T) => ReactElement | null;
  type MessageStyle = {
    highlights?: readonly string[];
    size?: number;
    weight?: number;
    color?: Tone;
    bubble?: boolean;
    terminal?: boolean;
    autolink?: boolean;
    htmlAsText?: boolean;
    hardBreaks?: boolean;
  };
  export const MessageBody: Template<MessageStyle & { format?: "plain" | "markdown" }>;
  export const PlainText: Template<MessageStyle>, MarkdownBody: Template<MessageStyle>;
  export const ToolCommand: Template, ToolRow: Template;
  export const CopyMessage: Template<{ label?: string }>, ToolOutput: Template<{ label?: string }>;
  export const GroupToggle: Template<{ label: string }>;
  export const WorkingIndicator: Template<{ label?: string }>, HistoryLoader: Template<{ label?: string }>;
  export const AssistantMessage: Template<MessageProps>,
    UserMessage: Template<MessageProps>,
    ToolCall: Template<MessageProps>,
    SteeringMessage: Template<MessageProps>,
    StatusMessage: Template<MessageProps>;
  export const AssistantBody: Template<Pick<MessageProps, "item" | "highlights">>;
  export const MessageActions: Template<Pick<MessageProps, "item">>;
  export const ToolGroup: Template<GroupProps>, MessageGroup: Template<GroupProps>;
  export interface MessageParts {
    AssistantBody: typeof AssistantBody;
    AssistantMessage: typeof AssistantMessage;
    UserMessage: typeof UserMessage;
    SteeringMessage: typeof SteeringMessage;
    StatusMessage: typeof StatusMessage;
    ToolCall: typeof ToolCall;
    ToolGroup: typeof ToolGroup;
    MessageGroup: typeof MessageGroup;
    MessageActions: typeof MessageActions;
    HistoryLoader: typeof HistoryLoader;
    WorkingIndicator: typeof WorkingIndicator;
  }
  export type ConversationProps = {
    session?: { id: string } | string | null;
    parts?: Partial<MessageParts>;
    gap?: number;
    format?: "markdown" | "plain";
    filter?: (item: ConversationItem) => boolean;
    rollup?: (item: ConversationItem) => boolean;
    groupBy?: (item: ConversationItem) => string | null | undefined;
    highlights?: (item: ConversationItem) => readonly string[];
  };
  export const Conversation: Template<ConversationProps>;
}
