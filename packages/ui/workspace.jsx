import React from "react";

// Layout and composition are ordinary public React components. Mount references
// keep independent retained roots alive as a parent moves or hides them.
export function workspaceComponents(ui) {
  const { Box, Column, Row, Text, Icon, Pressable, useRegion } = ui;
  const Mount = "Mount",
    Editor = "Editor",
    NativeMenu = "Menu";
  const Workspace = (props) => <Row gap={0} full fillHeight fill="paper" {...props} />;
  const Main = (props) => <Column grow={1} fillHeight gap={0} {...props} />;
  const Reading = ({ maxWidth = 754, children, ...props }) => (
    <Row justify grow={1} px={32} gap={0}>
      <Column grow={1} maxWidth={maxWidth} control="reading" fillHeight pb={24} gap={10} {...props}>
        {children}
      </Column>
    </Row>
  );
  const Region = ({ name }) => <Mount name={name} />;
  const Toolbar = (props) => <Row wrap full gap={7} {...props} />;
  const Binding = React.createContext(null);
  function Composer({ session, ...props }) {
    const id = session?.id ?? session;
    return (
      <Binding.Provider value={id ?? ""}>
        <Column
          control={id ? "composer-" + id : "composer"}
          full
          fill="raised"
          shadow
          radius={19}
          px={12}
          py={12}
          gap={10}
          {...props}
        />
      </Binding.Provider>
    );
  }
  function useComposer() {
    const id = React.useContext(Binding);
    const region = useRegion();
    return id
      ? { id, ...region.editors?.[id] }
      : { busy: region.busy, canSend: region.canSend, approval: region.approval };
  }
  function MessageEditor(props) {
    const { id, busy, approval } = useComposer();
    const placeholder = approval ? "Review the request above…" : busy ? "Steer this reply…" : "Ask anything…";
    return <Editor session={id || undefined} placeholder={placeholder} {...props} />;
  }
  const Divider = ({ vertical, ...props }) =>
    vertical ? (
      <Box width={1} height={14} fill="line" {...props} />
    ) : (
      <Box height={1} full fill="line" {...props} />
    );
  const IconButton = ({ icon, size = 17, tint = "muted", children, ...props }) => (
    <Pressable width={32} height={32} {...props}>
      {children ?? <Icon name={icon} size={size} color={tint} />}
    </Pressable>
  );
  const Menu = ({ children, label, ...props }) => (
    <NativeMenu editor={React.useContext(Binding)} label={label} px={6} gap={6} {...props}>
      {children ?? <Text color="ink">{label}</Text>}
      <Icon name="down" size={14} />
    </NativeMenu>
  );
  const Toggle = ({ label, value, onChange, ...props }) => (
    <Pressable
      label={label}
      active={value}
      onClick={() => onChange(!value)}
      px={8}
      fill={value ? "soft" : undefined}
      {...props}
    >
      <Text color="ink">{label}</Text>
      <Text color="muted">{value ? "On" : "Off"}</Text>
    </Pressable>
  );
  function Disclosure({ label, children, defaultOpen = false }) {
    const [open, set] = React.useState(defaultOpen);
    return (
      <Column>
        <Pressable label={label} onClick={() => set(!open)}>
          <Icon name={open ? "down" : "right"} />
          <Text>{label}</Text>
        </Pressable>
        {open && children}
      </Column>
    );
  }
  function SendButton(props) {
    const { id, busy, canSend } = useComposer();
    const label = busy ? "Steer" : "Send";
    if (busy && !canSend) return null;
    return (
      <IconButton
        icon="send"
        command="send"
        target={id}
        label={label}
        help={label + "  ↩"}
        control={id ? "send-" + id : "send"}
        width={34}
        height={34}
        radius={17}
        fill={canSend ? "ink" : "soft"}
        disabled={!canSend}
        size={19}
        tint={canSend ? "paper" : "muted"}
        {...props}
      />
    );
  }
  function StopButton(props) {
    const { id, busy } = useComposer();
    return (
      busy && (
        <Pressable
          target={id}
          label="Stop reply"
          help="Stop reply  Esc"
          command="stop"
          control={id ? "stop-" + id : "stop"}
          width={33}
          height={33}
          radius={17}
          fill="soft"
          {...props}
        >
          <Box width={12} height={12} radius={3} fill="ink" />
        </Pressable>
      )
    );
  }
  function HarnessMenu({ options, help }) {
    const { session } = useRegion();
    if (!session) return null;
    if (options.length) {
      return (
        <Menu
          control="harness"
          command="harness"
          label={"Harness: " + session.harness}
          help={help}
          value={session.harnessId ?? ""}
          options={options}
        >
          <Icon name="terminal" />
          <Text color="ink" weight={510}>{session.harness}</Text>
        </Menu>
      );
    }
    return (
      <Row px={6}>
        <Icon name="terminal" />
        <Text color="ink" weight={510} maxWidth={110}>
          {session.harness}
        </Text>
      </Row>
    );
  }
  // Older Composer exports already use HarnessLabel as their fallback.
  // Keep the extension point here so they inherit the current picker too.
  function HarnessLabel() {
    const { harnessChoices } = useRegion();
    if (!harnessChoices) return <HarnessMenu options={[]} />;
    return (
      <ui.Part name="composer.Harness" fallback={HarnessMenu} options={harnessChoices} help="Choose a harness" />
    );
  }
  function FolderButton() {
    const { folder, worktree, isolated, width } = useRegion();
    return (
      <Pressable
        label={folder + " · Start a chat in another folder"}
        command="folder"
        control="folder"
        px={6}
        gap={6}
        maxWidth={width * (worktree || isolated ? 0.23 : 0.47)}
      >
        <Icon name="folder" size={16} />
        <Text color="ink" weight={480}>
          {folder}
        </Text>
        <Icon name="down" size={14} />
      </Pressable>
    );
  }
  const SessionNotices = "Protection";
  const Prompt = ({ children, text = children }) => (
    <Pressable label={children} command="prompt" target={text} px={10}>
      <Text>{children}</Text>
    </Pressable>
  );

  return {
    useComposer,
    Workspace,
    Main,
    Reading,
    Region,
    Toolbar,
    Composer,
    MessageEditor,
    Divider,
    Menu,
    Toggle,
    Disclosure,
    IconButton,
    SendButton,
    StopButton,
    HarnessLabel,
    FolderButton,
    Prompt,
    TextInput: "TextInput",
    Spinner: "Spinner",
    Markdown: "Markdown",
    SessionNotices,
  };
}
