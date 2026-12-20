import React from "react";
import { Pressable, Row, Text, useRegion } from "@char/ui";

export default function Settings() {
  const { session, freehand } = useRegion();
  if (session?.harnessId !== "local.freehand#harness" || !freehand) return null;
  const billing = freehand.billing;
  const action = billing === "API credits" ? "Add API key…" : "Connect ChatGPT…";
  return (
    <Row justify control="freehand-info">
      <Pressable command="harness" target="settings" control="freehand-settings" label="Freehand settings" px={8}>
        <Text size={12}>GPT-6.3 Astra · High</Text>
        <Text size={12}>·</Text>
        <Text size={12} color="ink" weight={510}>
          {freehand.connected ? billing : action}
        </Text>
      </Pressable>
    </Row>
  );
}
