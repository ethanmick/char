import React from "react";
import { useRegion, type HarnessMenuProps } from "@char/ui";

export default function FreehandMenu({
  Inherited,
  ...props
}: HarnessMenuProps & { Inherited: React.ComponentType<HarnessMenuProps> }) {
  const { session } = useRegion();
  const active = session?.harnessId === "local.freehand#harness";
  if (!session?.freehandSettings || !(active || session.chooseHarness)) return <Inherited {...props} />;

  const options = [...props.options];
  options.push(["settings", "Freehand settings…"]);
  if (active && session.billing === "ChatGPT plan") options.push(["usage", "Manage usage…"]);
  return (
    <Inherited {...props} options={options} help={active ? "Freehand settings · GPT-6.3 Astra High" : props.help} />
  );
}
