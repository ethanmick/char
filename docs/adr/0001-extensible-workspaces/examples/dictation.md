# Replace dictation without rebuilding the composer

[Architecture decision](../README.md) · [All examples](README.md)

The shipped microphone button and shortcut both invoke `org.example.core.dictation#toggle`. The command delegates to the selected provider. The host supplies an audio stream and an editor transaction bound to the original session, insertion point and recording ID. Each provider declares what it can do.

| Provider | Behavior | Required access |
| --- | --- | --- |
| `org.example.core.dictation#cloud` | Capture a recording, upload on stop, insert the final transcript and discard temporary audio | Microphone, approved network destination and brokered credential |
| `org.example.speech.transcribe#local` | Run a local model, update provisional text as speech arrives and finalize on stop | Microphone, local model, scoped draft edit and trusted worker execution |

In `org.example.speech.transcribe`, a minimal registration delegates model inference to a worker packaged with the plugin.

```ts
import type { Host } from "@host/sdk";

export function activate(app: Host) {
  app.contribute("dictation.provider", {
    id: "local",
    title: "On-device transcription",
    streaming: true,
    offline: true,
    async start(recording) {
      const model = await app.models.local("speech");
      const stream = await model.transcribe(recording.audio);
      stream.onPartial(text => recording.editor.preview(text));
      return {
        async stop() {
          const text = await stream.finish();
          recording.editor.commit(text);
        },
        async cancel() {
          try { await stream.cancel(); }
          finally { recording.editor.discardPreview(); }
        }
      };
    }
  });
}
```

The user's selection is a small profile change.

```json
{
  "select": { "dictation.provider": "org.example.speech.transcribe#local" }
}
```

The host checks model readiness and permissions before opening the microphone. It offers setup when the model is absent, handles errors and invalidates late partials after cancellation or completion. It keeps edits outside the provisional span intact. Changing chats never redirects a recording into a different draft. If the originating edit range becomes invalid, offer the transcript for manual insertion.

For a waveform or custom recording flow, a package can independently offer a replacement for `org.example.core.dictation#button` in the same slot. It can still invoke the standard command. A user can keep the shipped control and select only the local provider.

**Verify** with the button and shortcut, then deny microphone permission, cancel midway and simulate a missing model. No implicit network request, lost draft or duplicate insertion is acceptable.
