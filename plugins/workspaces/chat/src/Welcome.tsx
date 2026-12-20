import React from "react";
import { Column, Icon, Text, Part, Slot, Pressable, useRegion } from "@char/ui";

function Greeting() {
  return (
    <Column align gap={14} pb={17}>
      <Icon name="ember" size={48} />
      <Text size={27} weight={580} color="ink">
        What should we work on?
      </Text>
    </Column>
  );
}
export default function Welcome() {
  const { session, short, hasError, progress, canCreate, host, state } = useRegion();
  if (!session && !canCreate && host) {
    if (state === "stopped") {
      return hasError ? null : <Text multiline>Local work stopped. Reopen Char to check your sessions.</Text>;
    }
    return (
      <Pressable control="reconnect" label={"Reconnect to " + host.name} command="retry" target={host.id} px={14} fill="soft">
        <Text color="ink" size={14} weight={520}>{"Reconnect to " + host.name}</Text>
      </Pressable>
    );
  }
  return (
    <>
      {!progress && (!short || !hasError) && <Part name="welcome.Greeting" fallback={Greeting} />}
      <Slot name="welcome.prompts" session={session} />
      {!session && canCreate && (
        <Pressable control="pick-workspace" label="Choose a workspace" command="new" px={14} fill="soft">
          <Text color="ink" size={14} weight={520}>
            Choose a workspace
          </Text>
        </Pressable>
      )}
    </>
  );
}
