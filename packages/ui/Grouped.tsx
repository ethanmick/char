// Replace just the list. Keep the inherited search, picker and footer.
import React, { useState } from "react";
import {
  ChatSidebar, VirtualList, Text, Button, SessionRow, HostRow,
  type Session, type SidebarProps,
} from "@char/ui";

function GroupedList({ hosts, sessions, query }: SidebarProps) {
  const [collapsed, setCollapsed] = useState(false);
  const groups = new Map<string, Session[]>();
  const review: Session[] = [];
  const search = query.trim().toLowerCase();
  for (const s of sessions) {
    if (!s.matchesDraft && !s.title.toLowerCase().includes(search)) continue;
    if (s.activity === "review") {
      review.push(s);
      continue;
    }
    const host = hosts.find(h => h.id === s.host);
    const folder = (hosts.length > 1 ? host?.name + " · " : "") + (s.workspace || "No folder");
    if (!groups.has(folder)) groups.set(folder, []);
    groups.get(folder)!.push(s);
  }
  type Item = Session | { id: string; content: React.ReactNode };
  const items: Item[] = hosts.filter(h => !h.online).map(h => ({
    id: "host-" + h.id, content: <HostRow host={h} />,
  }));
  if (review.length) {
    items.push({ id: "review", content: <Text variant="section">Awaiting approval</Text> }, ...review);
  }
  if (groups.size) {
    items.push({ id: "toggle", content: <Button onClick={() => setCollapsed(v => !v)}>
      {collapsed ? "Show workspaces" : "Hide workspaces"}
    </Button> });
    if (!collapsed) for (const [name, rows] of groups) {
      items.push({ id: "group-" + name, content: <Text variant="section">{name}</Text> }, ...rows);
    }
  } else if (!review.length) {
    items.push({ id: "empty", content: <Text>{search ? "No matching chats" : "No chats yet"}</Text> });
  }
  return <VirtualList items={items} itemKey={item => item.id} renderItem={item =>
    "content" in item ? item.content :
      <SessionRow session={item} disabled={!hosts.find(h => h.id === item.host)?.online} />
  } />;
}

const NoHeading = () => null;

export default function Grouped(props: SidebarProps) {
  return <ChatSidebar {...props} parts={{ SessionList: GroupedList, Heading: NoHeading }} />;
}
