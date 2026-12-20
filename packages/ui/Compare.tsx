// Read-only comparison example for Chat.tsx. All three placements keep
// independent scroll and copy state, including the two sharing a session.
import React, { useState } from "react";
import {
  Box, Conversation, Divider, Main, Menu, Region, Row, Text, Workspace, useRegion,
  type Session,
} from "@char/ui";

function Panel({ initial, plain = false }: { initial: Session; plain?: boolean }) {
  const { sessions } = useRegion();
  const [id, choose] = useState(initial.id);
  const current = sessions.find(s => s.id === id) ?? initial;
  return <Main px={18}>
    <Row drag height={52} full>
      <Menu label={"Choose chat · " + current.title} value={current.id} grow={1}
        options={sessions.map(s => [s.id, s.title])} onChange={choose}>
        <Text weight={550} color="ink" grow={1}>{current.title}</Text>
      </Menu>
      <Text size={12}>{plain ? "Plain text" : "Markdown"}</Text>
    </Row>
    <Divider />
    <Conversation session={current} format={plain ? "plain" : "markdown"} />
  </Main>;
}

export default function Compare() {
  const { sessions, compact } = useRegion();
  if (sessions.length < 2) return <Workspace>
    <Region name="Sidebar" />
    <Main px={24}>
      <Region name="Header" />
      <Region name="Conversation" />
      <Region name="Notices" />
      <Region name="Composer" />
    </Main>
  </Workspace>;
  return <Workspace pt={32}>
    <Panel initial={sessions[0]} />
    <Box fillHeight width={1} fill="line" />
    <Panel initial={sessions[1]} />
    {!compact && <>
      <Box fillHeight width={1} fill="line" />
      <Panel initial={sessions[0]} plain />
    </>}
  </Workspace>;
}
