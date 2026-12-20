import React from "react";
import { SessionNotices, Slot, useSelectedSession } from "@char/ui";

export default function Notices() {
  const session = useSelectedSession();
  return (
    <>
      <Slot name="notices.before" session={session} />
      <SessionNotices />
      <Slot name="notices.after" session={session} />
    </>
  );
}
