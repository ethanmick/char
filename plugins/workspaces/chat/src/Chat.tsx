import React from "react";
import { Workspace, Main, Reading, Region, Slot, Spacer, useRegion } from "@char/ui";

export default function Chat() {
  const { hasMessages, session } = useRegion();
  return (
    <Workspace>
      <Region name="Sidebar" />
      <Main>
        <Region name="Header" />
        <Reading>
          {!hasMessages && <Spacer />}
          <Region name={hasMessages ? "Conversation" : "Welcome"} />
          <Region name="Notices" />
          <Region name="Composer" />
          {!hasMessages && <Spacer grow={1.35} />}
        </Reading>
      </Main>
      <Slot name="workspace.inspector" session={session} />
    </Workspace>
  );
}
