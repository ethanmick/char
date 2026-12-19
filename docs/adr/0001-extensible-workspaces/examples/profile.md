# Change one part of a default

[Architecture decision](../README.md) · [All examples](README.md)

The shipped composer places attachments, branch, worktree and model controls on the left. Dictation and Send appear on the right. The user installs a ticket plugin and chooses to hide the microphone.

Save this patch at the user's chosen scope.

```json
{
  "hide": ["org.example.core.dictation#button"],
  "place": [
    {
      "id": "org.example.team.tickets#attach",
      "slot": "composer.leading",
      "after": "org.example.core.composer#attachments"
    }
  ]
}
```

| Effective layout | Leading controls | Trailing controls |
| --- | --- | --- |
| Shipped | Attach · Branch · Worktree · Model | Dictation · Send |
| With personal choices | Attach · Ticket · Branch · Worktree · Model | Send |
| After an update adds Context | Attach · Ticket · Branch · Worktree · Model · Context | Send |
| After restoring Dictation | Attach · Ticket · Branch · Worktree · Model · Context | Dictation · Send |

Hiding a button affects its visibility. Disabling dictation also removes command and shortcut access. Changing the [selected provider](dictation.md) changes all authorized ways to invoke it.

**Verify** by removing the ticket plugin. The toolbar should remain usable and explain the unresolved placement in settings. Reinstalling the same contribution restores its position.
