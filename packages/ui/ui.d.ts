declare module "@char/ui" {
  import type { ComponentType, ReactNode } from "react";
  export type Host = Readonly<{
    id: string;
    name: string;
    online: boolean;
    state: "online" | "stopped" | "offline" | "connecting";
  }>;
  export type Session = Readonly<{
    id: string;
    host: string;
    title: string;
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
    archived: boolean;
    hasArchived: boolean;
  }>;
  type Container = ComponentType<{ children?: ReactNode }>;
  export const Sidebar: Container, ScrollView: Container, Row: Container, Column: Container;
  export const ArchiveFilter: ComponentType, NewChat: ComponentType, SearchField: ComponentType, WorkspacePicker: ComponentType, Footer: ComponentType;
  export const HostRow: ComponentType<{ host: Host }>;
  export const SessionRow: ComponentType<{ session: Session; disabled?: boolean }>;
  export const Icon: ComponentType<{ name: "chat" | "folder" | "search" | "new" }>;
  export const Text: ComponentType<{ children: string; variant?: "heading" | "section" | "muted" }>;
  export const Button: ComponentType<{ children: string; onClick: () => void }>;
}
