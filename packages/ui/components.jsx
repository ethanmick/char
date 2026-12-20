import React, { memo, useContext, useState } from "react";

export function components(useSelected, api = {}) {
  const { Slot } = api;
  const part = (name, fallback) => api.resolvePart("sidebar." + name, fallback);
  const State = React.createContext(null);
  const Parts = React.createContext({});
  const useSidebar = () => useContext(State);
  const Sidebar = "Sidebar", Box = "Box", Icon = "Icon", SearchInput = "SearchInput";
  const Pressable = api.Pressable ?? "Pressable", ScrollView = "ScrollView", Browser = "Browser";
  const Row = props => <Box direction="row" center gap={6} {...props} />;
  const Column = props => <Box gap={4} {...props} />;
  const Spacer = props => <Box grow={1} {...props} />;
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
  function WorkspaceRow({ host, workspace }) {
    return <Pressable command="workspace" target={workspace.id} disabled={!host.online}
      label={"New chat on " + host.name + " in " + workspace.name} height={35} px={10} gap={9}>
      <Icon name="folder" /><Text grow={1} color="ink">{workspace.name}</Text>
    </Pressable>;
  }
  function BrowseButton({ host, local }) {
    return <Pressable command="browse" target={host.id} px={10} gap={9}
      label={local ? "Choose another folder on this Mac" : "Browse folders on " + host.name}>
      <Icon name="folder" /><Text grow={1} color="ink">{local ? "Other folder…" : "Browse folders…"}</Text>
    </Pressable>;
  }
  function WorkspacePicker() {
    const { hosts, browsing } = useSidebar();
    const parts = useContext(Parts);
    const Host = part("HostRow", parts.HostRow ?? HostRow);
    const Entry = part("WorkspaceRow", parts.WorkspaceRow ?? WorkspaceRow);
    const Browse = part("BrowseButton", parts.BrowseButton ?? BrowseButton);
    return <Column grow={1}>
      <Text variant="section">{hosts.find(h => h.id === browsing)?.name ?? "Choose a workspace"}</Text>
      <Slot name="sidebar.workspace.actions" hosts={hosts} />
      {browsing ? <Browser /> : <ScrollView>
        {hosts.map((host, i) => <React.Fragment key={host.id}>
          <Host host={host} />
          {host.workspaces?.map(ws => <Entry key={ws.id} host={host} workspace={ws} />)}
          {host.online && <Browse host={host} local={i === 0} />}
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
    const Title = part("SessionTitle", SessionTitle);
    return <Pressable command="select" target={session.id} active={active} disabled={disabled}
      height={subtitle ? 46 : 35} px={10} gap={9} fill={active ? "soft" : "rail"}>
      <Slot name="sidebar.session.leading" session={session} />
      {leading ?? <Icon name="chat" />}
      {subtitle ? <Column grow={1} gap={0}><Title session={session} grow={0} />{subtitle}</Column>
        : <Title session={session} />}
      {trailing ?? (!disabled && <SessionStatus session={session} />)}
      <Slot name="sidebar.session.trailing" session={session} />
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

  function GroupHeader({ title, count, collapsed, toggle }) {
    return <Pressable label={(collapsed ? "Expand " : "Collapse ") + title} onClick={toggle} px={10}>
      <Icon name={collapsed ? "right" : "down"} size={12} />
      <Text grow={1} weight={560} size={12}>{title}</Text><Text size={12}>{String(count)}</Text>
    </Pressable>;
  }

  // Flatten the hierarchy before windowing, so headers, pinning and collapsing
  // all share one scroll extent. A bad parent edge never loses a session.
  function hierarchy(rows, parentOf) {
    if (!parentOf) return rows;
    const ids = new Set(rows.map(s => s.id));
    const children = new Map();
    for (const session of rows) {
      const id = parentOf(session);
      const parent = ids.has(id) && id !== session.id ? id : null;
      if (!children.has(parent)) children.set(parent, []);
      children.get(parent).push(session);
    }
    const seen = new Set(), flat = [];
    for (const root of [...(children.get(null) ?? []), ...rows]) {
      if (seen.has(root.id)) continue;
      const stack = [{ session: root, depth: 0 }];
      while (stack.length) {
        const item = stack.pop();
        const key = item.session.id;
        if (seen.has(key)) continue;
        seen.add(key);
        flat.push({ ...item, key });
        const next = children.get(key) ?? [];
        for (let i = next.length - 1; i >= 0; --i)
          stack.push({ session:next[i], depth:item.depth + 1 });
      }
    }
    return flat;
  }

  const defaultLeading = () => <Icon name="chat" />;
  function SessionList(options) {
    const { hosts, sessions, multi, query, rowHeight, pinned, pinnable, preferenceKey = "sidebar" } =
      { ...useSidebar(), ...options };
    const groupBy = options.groupBy ?? api.resolveTemplate("sidebar.groupBy");
    const sortBy = options.sortBy ?? api.resolveTemplate("sidebar.sortBy");
    const parentOf = options.parentOf ?? api.resolveTemplate("sidebar.parentOf");
    const filters = api.contributions("sidebar.filter").map(entry => entry.component);
    if (options.filter) filters.push(options.filter);
    const filter = filters.length ? session => filters.every(match => match(session)) : null;
    const parts = { ...useContext(Parts), ...options.parts };
    const Host = part("HostRow", parts.HostRow ?? HostRow);
    const Header = part("GroupHeader", parts.GroupHeader ?? GroupHeader);
    const Entry = part("SessionRow", parts.SessionRow ?? SessionRow);
    const Leading = part("Leading", parts.Leading ?? defaultLeading);
    const Trailing = part("Trailing", parts.Trailing ?? SessionStatus);
    const [closed, setClosed] = api.useStore(preferenceKey + ".collapsed", []);
    const [pins, setPins] = api.useStore(preferenceKey + ".pins", []);
    const isPinned = typeof pinned === "function" ? pinned : session => (pinned ?? pins).includes(session.id);
    const search = query.trim().toLowerCase();
    let items = [];
    const available = new Map(hosts.map(host => [host.id, host.online]));
    const visible = search || filter ? sessions.filter(s => (!filter || filter(s)) &&
      (!search || s.matchesDraft || s.title.toLowerCase().includes(search))) : sessions;
    const rows = sortBy ? [...visible].sort(typeof sortBy === "function" ? sortBy :
      sortBy === "title" ? (a,b) => a.title.localeCompare(b.title) :
        (a,b) => (b[sortBy] ?? 0) - (a[sortBy] ?? 0)) : visible;

    const split = pinnable || pinned;
    const rest = split ? rows.filter(s => !isPinned(s)) : rows;
    function group(key, title, rows) {
      const collapsed = closed.includes(key);
      const toggle = () => setClosed(old => old.includes(key) ? old.filter(k => k !== key) : [...old,key]);
      items.push({ key, group:{ title, id:key, count:rows.length, collapsed, toggle } });
      if (!collapsed) for (const item of hierarchy(rows, parentOf)) items.push(item);
    }
    if (split) {
      const favorites = rows.filter(isPinned);
      if (favorites.length) group("pinned", "Pinned", favorites);
    }
    if (groupBy) {
      for (const host of hosts) if (!host.online) items.push({ key:"host-" + host.id, host });
      const groups = new Map();
      for (const session of rest) {
        const raw = typeof groupBy === "function" ? groupBy(session) : session[groupBy];
        const id = raw?.id ?? raw ?? session.host + "-none";
        const name = raw === session.project ? session.projectName : raw?.title ?? raw;
        const title = (multi && raw === session.project ?
          hosts.find(h => h.id === session.host)?.name + " · " : "") + (name || "No folder");
        if (!groups.has(id)) groups.set(id, {title, rows:[]});
        groups.get(id).rows.push(session);
      }
      for (const [id, g] of groups) group("group-" + id, g.title, g.rows);
    } else if (!multi && hosts.length === 1 && rest.length && !split) {
      items = hierarchy(rest, parentOf);
    } else for (const host of hosts) {
      if (multi) items.push({ key: "host-" + host.id, host });
      const owned = rest.filter(s => s.host === host.id);
      for (const item of hierarchy(owned, parentOf)) items.push(item);
      if (multi && !search && !owned.length && !split && host.online)
        items.push({ key: "empty-" + host.id, text: "No chats yet" });
    }
    if (!rows.length && (search || filter || !items.length))
      items.push({ key:"empty", text:search || filter ? "No matching chats" : "No chats yet" });

    return <VirtualList items={items} rowHeight={rowHeight} itemKey={item => item.id ?? item.key}
      renderItem={item => {
        if (item.text) return <Text px={10}>{item.text}</Text>;
        if (item.group) return <Header {...item.group} />;
        if (typeof item.host === "object") return <Host host={item.host} />;
        const session = item.session ?? item;
        const disabled = !available.get(session.host);
        const row = <Item Entry={Entry} Leading={Leading}
          Trailing={disabled && !parts.Trailing ? undefined : Trailing} session={session} disabled={disabled} />;
        if (!pinnable && !item.depth) return row;
        const active = pins.includes(session.id);
        const toggle = () => setPins(old => old.includes(session.id) ?
          old.filter(k => k !== session.id) : [...old, session.id]);
        return <Row gap={0}>
          {!!item.depth && <Box width={Math.min(item.depth, 5)*12}/>}
          <Box grow={1}>{row}</Box>
          {pinnable && <Pressable label={(active ? "Unpin " : "Pin ") + session.title}
            width={30} onClick={toggle}><Text color={active ? "accent" : "muted"}>{active ? "★" : "☆"}</Text></Pressable>}
        </Row>;
      }} />;
  }
  function ChatSidebar({ parts = {}, rowHeight, ...props }) {
    const New = part("NewChat", parts.NewChat ?? NewChat);
    const Picker = part("WorkspacePicker", parts.WorkspacePicker ?? WorkspacePicker);
    const Search = part("SearchField", parts.SearchField ?? SearchField);
    const Filter = part("ArchiveFilter", parts.ArchiveFilter ?? ArchiveFilter);
    const List = part("SessionList", parts.SessionList ?? SessionList);
    const Title = part("Heading", parts.Heading ?? Heading);
    const Bottom = part("Footer", parts.Footer ?? Footer);
    const { multi, hosts, choosing, archived, hasArchived } = props;
    return <Parts.Provider value={parts}><Sidebar>
      {(multi || hosts[0]?.online) && <New />}
      <Slot name="sidebar.actions" />
      {choosing ? <Picker /> : <>
        <Search />
        {archived || hasArchived ? <Filter /> : !multi && <Title />}
        <Slot name="sidebar.pinned" />
        <List {...props} rowHeight={rowHeight} />
      </>}
      <Slot name="sidebar.footer" />
      <Bottom />
    </Sidebar></Parts.Provider>;
  }
  const ui = { Sidebar, Box, Row, Column, Spacer, Text, Icon, Pressable, Button, ScrollView, VirtualList,
    ChatSidebar, SessionList, SessionRow, SessionTitle, SessionStatus, HostRow, GroupHeader, Footer, Heading, NewChat,
    SearchInput, SearchField, ArchiveFilter, WorkspacePicker, WorkspaceRow, BrowseButton, FolderBrowser: Browser, useSelected, useSidebar };
  return { ui, State };
}
