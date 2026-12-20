import React from "react";
import { Conversation, Slot, useSelectedSession } from "@char/ui";

export default function History() {
  const session = useSelectedSession();
  return (
    <>
      <Slot name="conversation.before" session={session} />
      <Conversation />
      <Slot name="conversation.after" session={session} />
    </>
  );
}
