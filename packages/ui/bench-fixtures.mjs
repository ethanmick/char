// The first two layouts emit identical native trees. The fixed range models
// the cost of mounting visible rows while the worker still has the full catalog.
export const visibleRows = 60;
export function decoratedSidebar({ memoized = false, windowed = false } = {}) {
  const rows = windowed ? `sessions.slice(0, ${visibleRows})` : "sessions";
  return `
    import React from "react";
    import { Sidebar, ScrollView, Row, Icon, Text, SessionRow } from "@char/ui";
    function Decorated({ session }) {
      return <Row>
        <Icon name="folder" />
        <SessionRow session={session} />
        <Text>{session.workspace}</Text>
      </Row>;
    }
    const Entry = ${memoized ? "React.memo(Decorated)" : "Decorated"};
    export default function App({ sessions }) {
      return <Sidebar><ScrollView>
        {${rows}.map(s => <Entry key={s.id} session={s} />)}
      </ScrollView></Sidebar>;
    }
  `;
}
