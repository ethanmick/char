import React from "react";
import {
  Sidebar, ArchiveFilter, NewChat, SearchField, ScrollView, Text, HostRow,
  SessionRow, WorkspacePicker, Footer, type SidebarProps,
} from "@char/ui";

export default function ChatSidebar({ hosts, sessions, query, multi, choosing, archived, hasArchived }: SidebarProps) {
  const search = query.trim().toLowerCase();
  const matches = sessions.filter(s => s.matchesDraft || s.title.toLowerCase().includes(search));
  return (
    <Sidebar>
      {(multi || hosts[0]?.online) && <NewChat />}
      {choosing ? <WorkspacePicker /> : <>
        <SearchField />
        {archived || hasArchived ? <ArchiveFilter /> : !multi && <Text variant="heading">Chats</Text>}
        <ScrollView>
          {hosts.map(host => {
            const rows = matches.filter(s => s.host === host.id);
            return (
              <React.Fragment key={host.id}>
                {multi && <HostRow host={host} />}
                {rows.map(s => <SessionRow key={s.id} session={s} disabled={!host.online} />)}
                {!search && !rows.length && (host.online || !multi) && <Text>No chats yet</Text>}
              </React.Fragment>
            );
          })}
          {search && !matches.length && <Text>No matching chats</Text>}
        </ScrollView>
      </>}
      <Footer />
    </Sidebar>
  );
}
