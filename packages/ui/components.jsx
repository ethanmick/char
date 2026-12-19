import React, { memo, useContext, useState } from "react";

export function components(useSelected) {
  const State = React.createContext(null);
  const Parts = React.createContext({});
  const useSidebar = () => useContext(State);
  const Sidebar = "Sidebar", Box = "Box", Icon = "Icon", SearchInput = "SearchInput";
  const Pressable = "Pressable", ScrollView = "ScrollView", Browser = "Browser";
  const Row = props => <Box direction="row" center gap={6} {...props} />;
  const Column = props => <Box gap={4} {...props} />;
  const Spacer = () => <Box grow={1} />;
  function Text({ variant, ...props }) {
    const Label = "Text";
    if (variant === "heading" || variant === "section") {
      return <Box px={10} height={32} center direction="row">
        <Label size={12} weight={560} grow={1} {...props} />
      </Box>;
    }
    return <Label {...props} />;
  }
  function Button({ children, onClick, ...props }) {
    return <Pressable label={children} onClick={onClick} px={10} {...props}>
      <Text grow={1} color="ink" weight={520}>{children}</Text>
    </Pressable>;
  }
  function NewChat() {
    const { choosing } = useSidebar();
    const title = choosing ? "Cancel" : "New chat";
    return <Pressable command="new" label={title} height={36} px={10} gap={9} fill="raised" border>
      <Icon name={choosing ? "close" : "new"} size={17} color="ink" />
      <Text color="ink" weight={540}>{title}</Text>
      <Spacer /><Text size={12}>⌘N</Text>
    </Pressable>;
  }
  function SearchField() {
    const { query } = useSidebar();
    return <Row px={10} height={34} gap={8}>
      <Icon name="search" /><SearchInput />
      {!!query && <Pressable command="clear" label="Clear search" width={22} height={22}>
        <Icon name="close" />
      </Pressable>}
    </Row>;
  }
  function ArchiveFilter() {
    const { archived } = useSidebar();
    return <Row px={10} pt={10}>
      <Text weight={560} size={12}>{archived ? "Archived" : "Chats"}</Text>
      <Spacer />
      <Pressable command="archive-filter" label={archived ? "Show chats" : "Show archived chats"} width={32}>
        <Icon name={archived ? "chat" : "archive"} />
      </Pressable>
    </Row>;
  }
  function Heading() {
    return <Text variant="heading">Chats</Text>;
  }
  function Footer() {
    return <Row px={9} height={56}><Icon name="ember" size={22} />
      <Text size={14} weight={640} color="ink">Char</Text>
    </Row>;
  }
  function HostRow({ host }) {
    return <Row height={32} px={10}>
      <Text grow={1} size={12} weight={560}>{host.name}</Text>
      {host.state === "connecting" && <Text size={12}>Connecting…</Text>}
      {host.state === "offline" && <Pressable command="retry" target={host.id} label={"Reconnect to " + host.name}>
        <Text size={12} color="accent">Offline · Retry</Text>
      </Pressable>}
      {host.state === "stopped" && <Pressable command="details" target={host.id} label="Show why local work stopped">
        <Text size={12} color="accent">Stopped · Details</Text>
      </Pressable>}
    </Row>;
  }
  function WorkspacePicker() {
    const { hosts, browsing } = useSidebar();
    const Host = useContext(Parts).HostRow ?? HostRow;
    return <Column grow={1}>
      <Text variant="section">{hosts.find(h => h.id === browsing)?.name ?? "Choose a workspace"}</Text>
      {browsing ? <Browser /> : <ScrollView>
        {hosts.map((host, i) => <React.Fragment key={host.id}>
          <Host host={host} />
          {host.workspaces?.map(ws => <Pressable key={ws.id} command="workspace" target={ws.id}
            disabled={!host.online} label={"New chat on " + host.name + " in " + ws.name} height={35} px={10} gap={9}>
            <Icon name="folder" /><Text grow={1} color="ink">{ws.name}</Text>
          </Pressable>)}
          {host.online && <Pressable command="browse" target={host.id} px={10} gap={9}
            label={i ? "Browse folders on " + host.name : "Choose another folder on this Mac"}>
            <Icon name="folder" /><Text grow={1} color="ink">{i ? "Browse folders…" : "Other folder…"}</Text>
          </Pressable>}
        </React.Fragment>)}
      </ScrollView>}
    </Column>;
  }
  function SessionStatus({ session }) {
    const status = { review: "Review", working: "Working", stopped: "Stopped" }[session.activity];
    if (status) return <Text size={11} weight={520} color={session.activity === "stopped" ? "muted" : "accent"}>{status}</Text>;
    return session.unread ? <Box width={7} height={7} radius={4} fill="accent" /> : null;
  }
  function SessionTitle({ session, grow = 1 }) {
    return <Text color="ink" grow={grow || undefined} target={session.id}>{session.title}</Text>;
  }
  const SessionRow = memo(function SessionRow({ session, disabled, leading, subtitle, trailing }) {
    const active = useSelected(session.id);
    return <Pressable command="select" target={session.id} active={active} disabled={disabled}
      height={subtitle ? 46 : 35} px={10} gap={9} fill={active ? "soft" : "rail"}>
      {leading ?? <Icon name="chat" />}
      {subtitle ? <Column grow={1} gap={0}><SessionTitle session={session} grow={0} />{subtitle}</Column>
        : <SessionTitle session={session} />}
      {trailing ?? (!disabled && <SessionStatus session={session} />)}
    </Pressable>;
  });

  // The host scrolls the full extent. Only range changes enter React.
  function VirtualList({ items, itemKey, renderItem, rowHeight = 38 }) {
    const [range, setRange] = useState({ start: 0, count: 60 });
    const start = Math.min(range.start, Math.max(0, items.length - range.count));
    const end = Math.min(items.length, start + range.count);
    const children = [];
    for (let i = start; i < end; i++) {
      children.push(<Box key={itemKey(items[i])} height={rowHeight}>{renderItem(items[i])}</Box>);
    }
    return <ScrollView rowHeight={rowHeight} onRange={setRange} gap={0}>
      <Box height={start * rowHeight} />
      {children}
      <Box height={(items.length - end) * rowHeight} />
    </ScrollView>;
  }

  const Item = memo(function Item({ Entry, Leading, Trailing, session, disabled }) {
    return <Entry session={session} disabled={disabled}
      leading={Leading && <Leading session={session} />} trailing={Trailing && <Trailing session={session} />} />;
  });

  function SessionList({ hosts, sessions, multi, query, rowHeight }) {
    const parts = useContext(Parts);
    const Host = parts.HostRow ?? HostRow;
    const Entry = parts.SessionRow ?? SessionRow;
    const Leading = parts.Leading, Trailing = parts.Trailing;
    const search = query.trim().toLowerCase();
    // The common single-host path can reuse the ordered catalog directly.
    const direct = !multi && !search && hosts.length === 1 && sessions.length > 0;
    const items = direct ? sessions : [];
    let found = false;
    if (!direct) for (const host of hosts) {
      if (multi) items.push({ key: "host-" + host.id, host });
      const before = items.length;
      for (const session of sessions) {
        if (session.host !== host.id || (search && !session.matchesDraft && !session.title.toLowerCase().includes(search))) continue;
        items.push(session);
        found = true;
      }
      if (!search && before === items.length && (host.online || !multi))
        items.push({ key: "empty-" + host.id, text: "No chats yet" });
    }
    if (search && !found) items.push({ key: "empty", text: "No matching chats" });
    return <VirtualList items={items} rowHeight={rowHeight} itemKey={item => item.id ?? item.key}
      renderItem={item => {
        if (item.text) return <Text px={10}>{item.text}</Text>;
        if (!item.id) return <Host host={item.host} />;
        return <Item Entry={Entry} Leading={Leading} Trailing={Trailing}
          session={item} disabled={!hosts.find(h => h.id === item.host)?.online} />;
      }} />;
  }
  function ChatSidebar({ parts = {}, rowHeight, ...props }) {
    const { NewChat: New = NewChat, WorkspacePicker: Picker = WorkspacePicker,
      SearchField: Search = SearchField, ArchiveFilter: Filter = ArchiveFilter,
      SessionList: List = SessionList, Heading: Title = Heading, Footer: Bottom = Footer } = parts;
    const { multi, hosts, choosing, archived, hasArchived } = props;
    return <Parts.Provider value={parts}><Sidebar>
      {(multi || hosts[0]?.online) && <New />}
      {choosing ? <Picker /> : <>
        <Search />
        {archived || hasArchived ? <Filter /> : !multi && <Title />}
        <List {...props} rowHeight={rowHeight} />
      </>}
      <Bottom />
    </Sidebar></Parts.Provider>;
  }
  const ui = { Sidebar, Box, Row, Column, Spacer, Text, Icon, Pressable, Button, ScrollView, VirtualList,
    ChatSidebar, SessionList, SessionRow, SessionTitle, SessionStatus, HostRow, Footer, Heading, NewChat,
    SearchInput, SearchField, ArchiveFilter, WorkspacePicker, useSelected, useSidebar };
  return { ui, State };
}
