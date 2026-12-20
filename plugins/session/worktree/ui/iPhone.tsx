import React from "react";
import { Picker, Row, Toggle, type SetupProps } from "@char/ios";

export default function Worktree({ value, defaultValue, local, configure }: SetupProps) {
  const isolated = value !== local;
  return (
    <Row>
      <Toggle label="Worktree" value={isolated}
        onChange={on => configure(on ? defaultValue : local)} />
      {isolated && (
        <Picker label="Base branch" value={value} onChange={configure} />
      )}
    </Row>
  );
}
