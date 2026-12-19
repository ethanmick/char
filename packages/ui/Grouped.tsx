// A complete replacement. Save as Sidebar.tsx in the profile's ui directory.
import React, { useState } from "react";
import {
  Sidebar, ArchiveFilter, NewChat, SearchField, ScrollView, Text, Button, SessionRow,
  WorkspacePicker, Footer, HostRow, type Session, type SidebarProps,
} from "@char/ui";

export default function Grouped({ hosts, sessions, query, choosing, multi, archived, hasArchived }: SidebarProps) {
  const [collapsed, setCollapsed] = useState(false);
  const groups = new Map<string, Session[]>();
  const review: Session[] = [];
  for (const s of sessions) {
    if (!s.matchesDraft && !s.title.toLowerCase().includes(query.trim().toLowerCase())) continue;
    if (s.activity === "review") {
      review.push(s);
      continue;
    }
    const host = hosts.find(h => h.id === s.host);
    const folder = (hosts.length > 1 ? host?.name + " · " : "") + (s.workspace || "No folder");
    if (!groups.has(folder)) groups.set(folder, []);
    groups.get(folder)!.push(s);
  }
  const row = (s: Session) => (
    <SessionRow key={s.id} session={s} disabled={!hosts.find(h => h.id === s.host)?.online} />
  );
  return (
    <Sidebar>
      {(multi || hosts[0]?.online) && <NewChat />}
      {choosing ? <WorkspacePicker /> : <>
        <SearchField />
        {(archived || hasArchived) && <ArchiveFilter />}
        <ScrollView>
          {hosts.filter(h => !h.online).map(h => <HostRow key={h.id} host={h} />)}
          {review.length > 0 && <>
            <Text variant="section">Awaiting approval</Text>
            {review.map(row)}
          </>}
          {groups.size > 0 && <Button onClick={() => setCollapsed(v => !v)}>
            {collapsed ? "Show workspaces" : "Hide workspaces"}
          </Button>}
          {!collapsed && Array.from(groups, ([name, rows]) => (
            <React.Fragment key={name}>
              <Text variant="section">{name}</Text>
              {rows.map(row)}
            </React.Fragment>
          ))}
          {!groups.size && !review.length && <Text>{query ? "No matching chats" : "No chats yet"}</Text>}
        </ScrollView>
      </>}
      <Footer />
    </Sidebar>
  );
}
