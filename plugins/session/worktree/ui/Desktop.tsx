import React from "react";
import { Menu, Icon, Text, Pressable, Part, useRegion } from "@char/ui";

function Mode() {
  const { worktree: p } = useRegion();
  if (!p) return null;
  const isolated = p.value !== p.local;
  const label = isolated ? "Worktree" : "Local";
  return (
    <Menu
      control="mode"
      label={"Workspace: " + label}
      command="configure"
      help="Work locally or start in a separate Git worktree"
      options={[
        [p.local, "Local · Use this folder"],
        [p.base, "Worktree · Start from a commit"],
      ]}
      value={isolated ? p.base : p.local}
    >
      <Text color="ink" weight={480}>
        {label}
      </Text>
    </Menu>
  );
}
function Branch() {
  const { worktree: p, width } = useRegion();
  if (!p || p.value === p.local || !p.branches.length) return null;
  const name = p.branches.find(([id]: string[]) => id === p.value)?.[1] ?? "Choose branch";
  const help =
    p.value === p.current
      ? "HEAD · Uses the current commit when you send. Uncommitted changes stay here."
      : "Start from " + name + " · Committed files only";
  return (
    <Menu
      control="base"
      label={"Base branch: " + help}
      help={help}
      command="configure"
      options={p.branches.map(([id, title]: string[]) => [
        id,
        id === p.current ? "HEAD · Current checkout when you send" : title,
      ])}
      value={p.value}
      maxWidth={Math.max(96, Math.min(230, width * 0.77 - 257))}
    >
      <Icon name="branch" />
      <Text weight={480} color="ink">
        {name}
      </Text>
    </Menu>
  );
}
function Path() {
  const { copiedPath } = useRegion();
  return (
    <Pressable command="copy-path" control="worktree-path" label="Copy worktree path" px={6}>
      <Icon name="branch" />
      <Text color="ink" weight={480}>
        {copiedPath ? "Path copied" : "Worktree"}
      </Text>
    </Pressable>
  );
}
export default function Worktree() {
  const { worktree, isolated } = useRegion();
  return isolated ? (
    <Part name="worktree.Path" fallback={Path} />
  ) : (
    worktree && (
      <>
        <Part name="worktree.Mode" fallback={Mode} />
        <Part name="worktree.Branch" fallback={Branch} />
      </>
    )
  );
}
