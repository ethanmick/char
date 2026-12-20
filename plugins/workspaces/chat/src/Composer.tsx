import React from "react";
import {
  Box,
  Row,
  Icon,
  Text,
  Pressable,
  Spinner,
  Spacer,
  Divider,
  MessageEditor,
  Composer,
  Toolbar,
  Slot,
  Part,
  StopButton,
  SendButton,
  HarnessLabel,
  Menu,
  FolderButton,
  useRegion,
} from "@char/ui";

function Editor() {
  const { busy, approval } = useRegion();
  return (
    <Box px={6} pt={3}>
      <MessageEditor
        placeholder={approval ? "Review the request above…" : busy ? "Steer this reply…" : "Ask anything…"}
      />
    </Box>
  );
}
function Harness() {
  const { session } = useRegion();
  const freehand = session?.harnessId === "local.freehand#harness";
  if (!session?.chooseHarness && !(freehand && session?.freehandSettings)) return <HarnessLabel />;
  const options: [string, string][] = [];
  if (session.chooseHarness) {
    options.push(["local.codex#harness", "Codex"], ["local.freehand#harness", "Freehand"]);
  }
  if (session.freehandSettings) {
    options.push(["settings", "Freehand settings…"]);
    if (freehand && session.billing === "ChatGPT plan") options.push(["usage", "Manage usage…"]);
  }
  return (
    <Menu control="harness" command="harness" label={"Harness: " + session.harness}
      help={freehand ? "Freehand settings · GPT-6.3 Astra High" : "Choose a harness"}
      value={session.harnessId ?? ""} options={options}>
      <Icon name="terminal" />
      <Text color="ink" weight={510}>{session.harness}</Text>
    </Menu>
  );
}
const defaults = {
  "composer.leading": [
    { id: "harness", component: Harness },
    { id: "separator", component: () => <Divider vertical /> },
    { id: "folder", component: FolderButton },
  ],
  "composer.trailing": [
    { id: "stop", component: StopButton },
    { id: "send", component: SendButton },
  ],
};
function Controls() {
  const { session } = useRegion();
  return (
    <Toolbar>
      <Slot name="composer.leading" session={session} defaults={defaults} />
      <Slot name="composer.setup" session={session} defaults={defaults} />
      <Spacer />
      <Slot name="composer.trailing" session={session} defaults={defaults} />
    </Toolbar>
  );
}
function State() {
  const { session, state, host, progress, retained } = useRegion();
  switch (state) {
    case "offline":
      return (
        host && (
          <Row align gap={12}>
            <Text weight={480}>{host.name + " offline · Last known state"}</Text>
            <Pressable label="Retry connection" command="retry" target={host.id} control="reconnect" px={8}>
              <Text color="ink" weight={540}>
                Retry
              </Text>
            </Pressable>
          </Row>
        )
      );
    case "progress":
      return (
        <Row align height={56} gap={8} fill="rail" radius={14}>
          <Spinner />
          <Text color="ink" size={14} weight={480}>
            {progress ?? ""}
          </Text>
        </Row>
      );
    case "archived":
      return (
        <Row gap={12} py={12} px={12} fill="rail" radius={14}>
          <Icon name="archive" size={17} />
          <Text grow={1} size={14} weight={480} color="ink">
            {retained ? "Archived · Worktree kept on disk" : "Chat archived"}
          </Text>
          <Pressable label="Restore chat" command="restore" control="restore" px={12} fill="ink">
            <Text color="paper" weight={540}>
              Restore chat
            </Text>
          </Pressable>
        </Row>
      );
    default:
      return (
        <Row align>
          <Text multiline selectable size={14} weight={480}>
            {state === "stopped"
              ? "Local work stopped. Reopen Char to check your sessions."
              : state === "unbound"
                ? "This chat has no folder. To continue, quit Char and run\nchar bind --session " +
                  session?.number +
                  " --workspace /path/to/project"
                : "This chat is read-only. Start a new chat to continue."}
          </Text>
        </Row>
      );
  }
}
export default function ChatComposer() {
  const { session, state } = useRegion();
  if (!session) return null;
  if (state !== "ready") return <Part name={"session." + state} fallback={State} session={session} />;
  return (
    <>
      <Slot name="composer.above" session={session} defaults={defaults} />
      <Composer>
        <Slot name="composer.attachments" session={session} />
        <Part name="composer.Editor" fallback={Editor} />
        <Part name="composer.Toolbar" fallback={Controls} />
      </Composer>
      {session.harnessId === "local.freehand#harness" && session.freehandSettings && (
        <Row justify control="freehand-info">
          <Pressable command="harness" target="settings" control="freehand-settings"
            label="Freehand settings" px={8}>
            <Text size={12}>GPT-6.3 Astra · High</Text>
            <Text size={12}>·</Text>
            <Text size={12} color="ink" weight={510}>
              {session.connected ? (session.billing ?? "ChatGPT plan") : session.billing === "API credits" ? "Add API key…" : "Connect ChatGPT…"}
            </Text>
          </Pressable>
        </Row>
      )}
      <Slot name="composer.below" session={session} defaults={defaults} />
    </>
  );
}
