import React from "react";
import { Row, Box, Text, IconButton, Part, Slot, Spacer, useRegion } from "@char/ui";

function Title() {
  const { session, hasMessages } = useRegion();
  return session && hasMessages ? (
    <Text grow={1} weight={550} color="ink">
      {session.title}
    </Text>
  ) : (
    <Spacer />
  );
}
function Archive() {
  return (
    useRegion().canArchive && (
      <IconButton command="archive" label="Archive chat" icon="archive" control="archive" />
    )
  );
}
export default function Header() {
  const { sidebarVisible, rightSidebar, canCreate, session } = useRegion();
  return (
    <Row height={52} px={20} gap={10} full drag>
      {(!sidebarVisible || rightSidebar) && <Box width={94} />}
      <Part name="header.Title" fallback={Title} />
      <Slot name="header.actions" session={session} defaults={[{ id: "archive", component: Archive }]} />
      {!sidebarVisible && canCreate && (
        <IconButton command="new" label="New chat  ⌘N" icon="new" control="new-compact" />
      )}
    </Row>
  );
}
