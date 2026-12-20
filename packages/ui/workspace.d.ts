declare module "@char/ui" {
  import type { ComponentType, ReactNode } from "react";
  export interface Commands {
    send: undefined;
    stop: undefined;
    archive: undefined;
    restore: undefined;
    folder: undefined;
    toggle: undefined;
    find: undefined;
    "copy-path": undefined;
    harness: string;
    configure: string;
    prompt: string;
  }
  export type RegionName = "Header" | "Welcome" | "Composer" | "Conversation" | "Sidebar" | "Notices";
  export type CurrentSession = Readonly<{
    id: string;
    number: number;
    title: string;
    harness: string;
    harnessId?: string;
    /** @deprecated Use the Composer region's harnessChoices. */
    chooseHarness?: boolean;
    /** @deprecated Use the Composer region's freehand status. */
    freehandSettings?: boolean;
    /** @deprecated Use freehand.connected on the Composer region. */
    connected?: boolean;
    /** @deprecated Use freehand.billing on the Composer region. */
    billing?: string;
    archived: boolean;
    activity: string;
    hasMessages: boolean;
  }>;
  export type RegionProps = Readonly<{
    session: CurrentSession | null;
    sessions: readonly Session[];
    busy: boolean;
    hasMessages: boolean;
    canArchive: boolean;
    canSend: boolean;
    canCreate: boolean;
    approval: boolean;
    compact: boolean;
    rightSidebar: boolean;
    sidebarVisible: boolean;
    hasError: boolean;
    progress: string | null;
    short: boolean;
    host: { name: string; id: string } | null;
    state: "empty" | "ready" | "archived" | "offline" | "stopped" | "unbound" | "unavailable" | "progress";
    width: number;
    folder: string;
    isolated: boolean;
    retained: boolean;
    copiedPath: boolean;
    harnessChoices?: [string, string][];
    freehand?: null | { connected: boolean; billing: "ChatGPT plan" | "API credits" };
    worktree: null | {
      base: string;
      current: string;
      currentBranch: string | null;
      local: string;
      value: string;
      branches: [string, string][];
    };
  }>;
  export function useRegion(): RegionProps;
  export function useSelectedSession(): CurrentSession | null;
  type Frame = ComponentType<Style & { children?: ReactNode }>;
  export const Workspace: Frame, Main: Frame, Reading: Frame, Toolbar: Frame;
  export const Composer: ComponentType<
    Style & { session?: string | { id: string } | null; children?: ReactNode }
  >;
  export function useComposer(): { id?: string; busy?: boolean; canSend?: boolean; approval?: boolean };
  export const Region: ComponentType<{ name: RegionName }>;
  export const TextInput: ComponentType<
    Style & { label: string; placeholder?: string; defaultValue?: string; onChange: (text: string) => void }
  >;
  export const MessageEditor: ComponentType<Style & { placeholder?: string; label?: string }>;
  export const Divider: ComponentType<Style & { vertical?: boolean }>;
  export type HarnessMenuProps = {
    options: [string, string][];
    help: string;
  };
  export const Menu: ComponentType<
    Style & { label: string; value: string; options: [string, string][]; children?: ReactNode } & (
        | { command: "configure" | "harness" }
        | { onChange: (id: string) => void }
      )
  >;
  export const IconButton: ComponentType<
    Style & {
      icon: string;
      size?: number;
      tint?: Tone;
      label: string;
      disabled?: boolean;
      children?: ReactNode;
    } & ({ command: keyof Commands; target?: string } | { onClick: () => void })
  >;
  export const Toggle: ComponentType<
    Style & { label: string; value: boolean; onChange: (value: boolean) => void }
  >;
  export const Disclosure: ComponentType<{ label: string; defaultOpen?: boolean; children?: ReactNode }>;
  export const SendButton: Frame,
    StopButton: Frame,
    HarnessLabel: Frame,
    FolderButton: Frame,
    Spinner: Frame,
    SessionNotices: Frame;
  export const Prompt: ComponentType<{ children: string; text?: string }>;
  export const Markdown: ComponentType<Style & { source: string }>;
}
