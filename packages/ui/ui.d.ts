declare module "@char/ui" {
  import type { ComponentType, ReactNode } from "react";
  export type Host = Readonly<{
    id: string;
    name: string;
    online: boolean;
    workspaces?: readonly { id: string; name: string }[];
    state: "online" | "stopped" | "offline" | "connecting";
  }>;
  export type Session = Readonly<{
    id: string;
    host: string;
    title: string;
    harness: string;
    workspace: string;
    activity: "idle" | "working" | "review" | "stopped";
    unread: boolean;
    matchesDraft: boolean;
    archived: boolean;
  }>;
  export type SidebarProps = Readonly<{
    hosts: readonly Host[];
    sessions: readonly Session[];
    query: string;
    multi: boolean;
    choosing: boolean;
    browsing?: string | null;
    archived: boolean;
    hasArchived: boolean;
  }>;
  export type Tone = "ink" | "muted" | "accent" | "raised" | "soft" | "rail" | "paper" | "line";
  export type Style = {
    width?: number; height?: number; grow?: number; gap?: number; px?: number;
    pt?: number; radius?: number; center?: boolean; fill?: Tone; border?: boolean;
  };
  type Container = ComponentType<Style & { children?: ReactNode }>;
  export const Sidebar: ComponentType<{ children?: ReactNode }>;
  export const ScrollView: Container, Row: Container, Column: Container;
  export const Box: ComponentType<Style & { direction?: "row" | "column"; children?: ReactNode }>;
  export const Spacer: ComponentType;
  export const Icon: ComponentType<Style & {
    name: "chat" | "folder" | "search" | "new" | "archive" | "close" | "ember" | "terminal" | "branch";
    size?: number; color?: Tone;
  }>;
  export const Text: ComponentType<Style & {
    children: string; variant?: "heading" | "section" | "muted";
    color?: Tone; size?: number; weight?: number;
  }>;
  export const Button: ComponentType<Style & { children: string; disabled?: boolean; onClick: () => void }>;
  type Action =
    | { command?: never; label: string; onClick: () => void }
    | { command: "new" | "clear" | "archive-filter"; label: string; onClick?: never }
    | { command: "select"; target: string; label?: string; onClick?: never }
    | { command: "retry" | "details" | "workspace" | "browse"; target: string; label: string; onClick?: never };
  export const Pressable: ComponentType<Style & Action & {
    children?: ReactNode; active?: boolean; disabled?: boolean;
  }>;
  export function VirtualList<T>(props: {
    items: readonly T[]; rowHeight?: number; itemKey: (item: T) => string;
    renderItem: (item: T) => ReactNode;
  }): ReactNode;
  export function useSelected(id: string): boolean;
  export function useSidebar(): SidebarProps;
  export const SearchInput: ComponentType, ArchiveFilter: ComponentType, NewChat: ComponentType,
    SearchField: ComponentType, WorkspacePicker: ComponentType, Heading: ComponentType, Footer: ComponentType;
  export const HostRow: ComponentType<{ host: Host }>;
  type Accessory = ComponentType<{ session: Session }>;
  export const SessionTitle: ComponentType<{ session: Session; grow?: number }>, SessionStatus: Accessory;
  export type SessionRowProps = {
    session: Session; disabled?: boolean; leading?: ReactNode; subtitle?: ReactNode; trailing?: ReactNode;
  };
  export const SessionRow: ComponentType<SessionRowProps>;
  export const SessionList: ComponentType<SidebarProps & { rowHeight?: number }>;
  export type SidebarParts = Partial<{
    NewChat: typeof NewChat; SearchField: typeof SearchField; ArchiveFilter: typeof ArchiveFilter;
    WorkspacePicker: typeof WorkspacePicker; Heading: typeof Heading; Footer: typeof Footer; HostRow: typeof HostRow;
    SessionList: typeof SessionList; SessionRow: typeof SessionRow; Leading: Accessory; Trailing: Accessory;
  }>;
  export const ChatSidebar: ComponentType<SidebarProps & { parts?: SidebarParts; rowHeight?: number }>;
}

declare module "@char/ios" {
  import type { ComponentType, ReactNode } from "react";
  export type SetupProps = Readonly<{
    value: string;
    defaultValue: string;
    local: string;
    configure: (value: string) => void;
  }>;
  type Group = ComponentType<{ children: ReactNode; gap?: number }>;
  export const Row: Group, Column: Group;
  export const Text: ComponentType<{ children: string }>;
  export const Button: ComponentType<{ children: string; onClick: () => void }>;
  export const Toggle: ComponentType<{ label: string; value: boolean; onChange: (value: boolean) => void }>;
  /** Searchable native sheet backed by the plugin's session choices. */
  export const Picker: ComponentType<{ label: string; value: string; onChange: (value: string) => void }>;
}
