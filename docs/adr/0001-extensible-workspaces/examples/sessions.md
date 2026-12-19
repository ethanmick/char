# Discover a session and hand off a result

[Architecture decision](../README.md) · [All examples](README.md)

An agent adapter registers a provider at activation. The host launches a trusted worker, negotiates a protocol version, and requests provider capabilities. A provider can report an existing remote session without giving the host its private context.

```json
{
  "jsonrpc": "2.0",
  "id": 1,
  "result": {
    "provider": "@team/build#provider",
    "capabilities": ["session.list", "session.resume", "turn.start", "turn.cancel"],
    "sessions": [{ "remote": "run-92", "title": "Reproduce the build failure" }]
  }
}
```

The host maps the provider, account scope and opaque handle to a stable local ID such as `s-17`. That ID can be referenced by a link, a ticket or the active selection. A second provider can use the same remote string without colliding. Missing providers leave authorized local history readable. Reinstalling the original provider can restore execution.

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
