# Discover a session and hand off a result

[Architecture decision](../README.md) · [All examples](README.md)

A harness reports an existing session named **Reproduce the build failure** with handle `run-92`. The runtime resolves the [session binding](../../0002-char-runtime/README.md#sessions) to local ID `s-17`. A ticket, a link and the active selection all use `s-17`. Another account can have its own `run-92` without receiving this handoff.

An orchestration plugin can send a user-approved summary to another session. The host checks destination access, disclosure scope, execution budget and the delivery ID before enqueueing it.

```ts
import type { Host } from "@host/sdk";

export async function handoff(api: Host, source: string, target: string) {
  const approved = await api.handoffs.review({ source, target, content: "summary" });
  if (!approved) return;
  await api.handoffs.send({
    deliveryId: approved.id,
    grant: approved.grant,
    source,
    target,
    text: approved.text
  });
}
```

A board can subscribe to accepted, delivered, failed and cancelled events. Opening a board entry navigates to the local session. A team can replace direct handoffs with task queues or a shared board without coupling the host to a particular agent's coordination model.

**Verify** by retrying the same delivery ID and checking that the target receives a single message. Reject a handoff across a restricted workspace boundary. Keep the destination's existing draft untouched.
