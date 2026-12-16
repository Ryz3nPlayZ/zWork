# Third-party notices

zWork is MIT-licensed. Some of its code was ported from the open-source
projects below. Each ported file names its source in a header comment.

## claude-mem

- Source: https://github.com/thedotmack/claude-mem
- Licence: Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0)

Its NOTICE file, reproduced as the licence requires:

```
Claude-Mem
Copyright 2026 Alex Newman

This product includes software developed for the Claude-Mem project.

Licensed under the Apache License, Version 2.0.
```

What zWork took, and how it was changed:

| zWork file | From claude-mem | Changes |
| --- | --- | --- |
| `sidecar-rust/src/memory/capture.rs` | `plugin/modes/group-chat.json` (observer prompt: identity, role, what to record, when to skip, field guidance, footer); `src/sdk/prompts.ts` (`observerInstructions`, `observationSkeleton`, `buildInitPrompt`, `wrapPriorContext`, `truncatePromptText`, the untrusted-transcript protocol); `src/sdk/parser.ts` (`stripCodeFences`, `maskXmlLiteralMarkup`, `extractField`, `extractTypeField`, `extractArrayElements`, `decodeXmlReferences`, the skip reply, concept clean-up, unstructured-text salvage) | Translated from TypeScript to Rust. Prompt reworded for one person talking to their assistant rather than a group chat or coding session. Observation types narrowed to fact / preference / person / decision / plan. Added a `<replaces>` field so a note can update an older one. Narrative folded into the subtitle. Output written as Markdown notes instead of SQLite rows. Secrets scrubbed before saving. |
| `sidecar-rust/src/memory/mod.rs` (`load_snapshot`) | `src/services/context/sections/TimelineRenderer.ts` (`renderAgentTimeline`) and `src/services/context/formatters/AgentFormatter.ts`: day-grouped index of titles, "N more" footer, full-entry vs title-only split | Rows show title and kind only. Preferences and people go in full into a small profile block; the rest is a title index capped at 30 rows. |

## claude-rolling-context

- Source: https://github.com/NodeNestor/claude-rolling-context
- Licence: MIT

```
MIT License

Copyright (c) 2026 NodeNestor

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

| zWork file | From claude-rolling-context | Changes |
| --- | --- | --- |
| `sidecar-rust/src/harness/compaction.rs` (`ROLLING_TRIGGER_TOKENS`, `should_compact`) | The absolute 100,000-token trigger (`ROLLING_CONTEXT_TRIGGER`) | Applied as a ceiling on zWork's existing window-minus-reserve trigger, so very large context windows still compact. zWork's own rolling summary was kept; it already merges summaries and keeps recent turns. |

## basic-memory (format only, no code)

- Source: https://github.com/basicmachines-co/basic-memory
- Licence: AGPL-3.0

zWork's memory notes follow basic-memory's published note format (front
matter `title` / `type` / `tags` / `permalink`, observations as
`- [category] text #tag (context)`, relations as `- relation [[Target]]`),
so the two folders can be read by either tool. No basic-memory code was
copied; zWork's parser and search index (`sidecar-rust/src/memory/store.rs`)
were written separately.
