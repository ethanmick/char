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
    project: string | null;
    projectName: string;
    created: number;
    recent: number;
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
    py?: number; pb?: number; full?: boolean; fillHeight?: boolean; maxWidth?: number;
    wrap?: boolean; drag?: boolean; align?: boolean; justify?: boolean; shadow?: boolean;
    help?: string; control?: string; multiline?: boolean; selectable?: boolean;
    pt?: number; radius?: number; center?: boolean; fill?: Tone; border?: boolean;
  };
  type Container = ComponentType<Style & { children?: ReactNode }>;
  export const Sidebar: ComponentType<{ children?: ReactNode }>;
  export const ScrollView: Container, Row: Container, Column: Container;
  export const Box: ComponentType<Style & { direction?: "row" | "column"; children?: ReactNode }>;
  export const Spacer: ComponentType<Style>;
  export const Icon: ComponentType<Style & {
    name: "chat" | "folder" | "search" | "new" | "archive" | "close" | "ember" | "terminal" | "branch" | "down" | "right" | "send" | "copy" | "check" | "sidebar";
    size?: number; color?: Tone;
  }>;
  export const Text: ComponentType<Style & {
    children: string; variant?: "heading" | "section" | "muted";
    color?: Tone; size?: number; weight?: number;
  }>;
  export interface Commands {
    new: undefined; clear: undefined; "archive-filter": undefined;
    select: string; retry: string; details: string; workspace: string; browse: string;
  }
  export type CommandId = keyof Commands | `${string}#${string}`;
  type Command = {
    [K in keyof Commands]: { command: K; onClick?: never } &
      (Commands[K] extends string ? { target: string } : { target?: never })
  }[keyof Commands] | { command: `${string}#${string}`; target?: string; onClick?: never };
  type Action = { command?: never; label: string; onClick: () => void }
    | (Command & { label: string }) | { command: "select"; target: string; label?: string };
  export const Button: ComponentType<Style & { children: string; disabled?: boolean } &
    (Command | { command?: never; onClick: () => void })>;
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
  export const WorkspaceRow: ComponentType<{host: Host; workspace: {id:string;name:string}}>;
  export const BrowseButton: ComponentType<{host: Host; local:boolean}>;
  export const FolderBrowser: ComponentType;
  type Accessory = ComponentType<{ session: Session }>;
  export const SessionTitle: ComponentType<{ session: Session; grow?: number }>, SessionStatus: Accessory;
  export type SessionRowProps = {
    session: Session; disabled?: boolean; leading?: ReactNode; subtitle?: ReactNode; trailing?: ReactNode;
  };
  export const SessionRow: ComponentType<SessionRowProps>;
  export interface GroupHeaderProps {
    title: string; id: string; count: number; collapsed: boolean; toggle: () => void;
  }
  export const GroupHeader: ComponentType<GroupHeaderProps>;
  export interface Organization {
    groupBy?: "project" | "workspace" | "activity" | "harness" |
       ((session: Session) => string | null | { id: string; title: string });
    filter?: (session: Session) => boolean;
    sortBy?: "recent" | "created" | "title" | ((a: Session, b: Session) => number);
    parentOf?: (session: Session) => string | null | undefined;
    preferenceKey?: string;
    rowHeight?: number;
    parts?: SidebarParts;
    pinnable?: boolean;
    pinned?: readonly string[] | ((session: Session) => boolean);
  }
  export const SessionList: ComponentType<Partial<SidebarProps> & Organization>;
  export type SidebarParts = Partial<{
    NewChat: typeof NewChat; SearchField: typeof SearchField; ArchiveFilter: typeof ArchiveFilter;
    WorkspaceRow: typeof WorkspaceRow; BrowseButton: typeof BrowseButton;
    WorkspacePicker: typeof WorkspacePicker; Heading: typeof Heading; Footer: typeof Footer; HostRow: typeof HostRow;
    GroupHeader: typeof GroupHeader; SessionList: ComponentType<SidebarProps & Organization>; SessionRow: typeof SessionRow; Leading: Accessory; Trailing: Accessory;
  }>;
  export const ChatSidebar: ComponentType<SidebarProps & Organization>;
  export type Placement = { id: string; component: ComponentType<any>; order?: number; before?: string; after?: string };
  export const Slot: ComponentType<{
    name: string; defaults?: readonly Placement[] | Record<string, readonly Placement[]>;
    [prop: string]: unknown;
  }>;
  export const Part: ComponentType<{ name: string; fallback: ComponentType<any>; [prop: string]: unknown }>;
  export function resolvePart<T>(name: string, fallback: ComponentType<T>): ComponentType<T>;
  export function resolveTemplate<T>(name: string, fallback: (props: T) => ReactNode): (props: T) => ReactNode;
  export function contributions(slot: string): Placement[];
  export function inspect(): {
    region?: string; sdk: number; commands: string[]; shortcuts: {key:string;command:string;target?:string}[];
    contributions: {id:string;owner:string;slot?:string;part?:string}[];
  };
  export function useStore<T>(key: string, initial: T): [T, (next: T | null | ((value: T) => T | null)) => void];
  export function resolveCommand(id: CommandId, props?: {label?:string;target?:string;disabled?:boolean}):
      {command:keyof Commands;label?:string;target?:string;disabled:boolean} | null;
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
