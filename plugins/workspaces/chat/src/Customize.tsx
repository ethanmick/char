import React from "react";
import {
  Box, Column, Composer, HarnessLabel, Icon, IconButton, Main, MessageEditor,
  Part, Pressable, Reading, Region, Row, SendButton, Slot, Spacer,
  StopButton, Text, Toolbar, Workspace, useRegion,
} from "@char/ui";

const prompts = [
  {
    id: "customize.harness",
    component: () => (
      <Pressable control="suggest-harness" label="Hide the harness label" command="prompt"
        target="Hide the harness label in the main composer." fill="soft" radius={10} px={12}>
        <Text color="ink">Hide the harness label</Text>
      </Pressable>
    ),
  },
  {
    id: "customize.group",
    component: () => (
      <Pressable control="suggest-group" label="Group chats by project" command="prompt"
        target="Group chats by project in the sidebar." fill="soft" radius={10} px={12}>
        <Text color="ink">Group chats by project</Text>
      </Pressable>
    ),
  },
];

function Welcome() {
  const { short, session, canSend } = useRegion();
  return (
    <Column gap={14} full>
      {!short && <Icon name="ember" size={38} />}
      <Text color="ink" size={22} weight={580} multiline>What would you like to change?</Text>
      {!canSend && <Column gap={8} full>
        <Slot name="customize.prompts" session={session} defaults={prompts} />
      </Column>}
    </Column>
  );
}

function Editor() {
  const { session, busy } = useRegion();
  return (
    <Composer>
      <Box px={6} pt={3}>
        <MessageEditor placeholder={busy ? "Steer this reply…" : "Describe a change to Char…"} />
      </Box>
      <Toolbar>
        <HarnessLabel />
        <Slot name="customize.tools" session={session} />
        <Spacer />
        <StopButton />
        <SendButton />
      </Toolbar>
    </Composer>
  );
}

export default function Customize() {
  const { session, hasMessages, hasError, state, sidebarVisible } = useRegion();
  return (
    <Workspace>
      <Region name="Sidebar" />
      <Main>
        <Row height={52} px={16} full drag align>
          {!sidebarVisible && <Box width={104} />}
          <Text weight={550} color="ink">Customize Char</Text>
          <Spacer />
          <Slot name="customize.actions" session={session} />
          {!sidebarVisible && (
            <IconButton command="new" icon="new" label="New customization chat  ⌘N" control="new-compact" />
          )}
        </Row>
        <Reading>
          {hasMessages ? <Region name="Conversation" /> : <>
            <Spacer />
            {!hasError && <Part name="customize.Welcome" fallback={Welcome} />}
            <Spacer />
          </>}
          <Region name="Notices" />
          {state === "ready" ? <Part name="customize.Editor" fallback={Editor} /> : <Region name="Composer" />}
        </Reading>
      </Main>
    </Workspace>
  );
}
