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

## Freefall

- Source: https://github.com/walidboulanouar/freefall
- Licence: MIT

```
MIT License

Copyright (c) 2026 Freefall contributors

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

| zWork file | From Freefall | Changes |
| --- | --- | --- |
| `sidecar-rust/src/pilot/gate.rs` | `src/freefall/safety/gate.py` (check order, delete / send / close shortcut lists per platform, Return outside a search or address field asks, typed line breaks ask, deny rules for scripts piped from the internet and `sudo` in a terminal); `src/freefall/decide/local.py` (`RISKY`, `RISKY_I18N`, `RISKY_I18N_PLAIN`, `BACKS_OUT`, invisible-character and look-alike-letter folding) | Translated from Python to Rust. Element commands only, so pixel-click rules are gone. No model risk score: risky element names, shortcuts and fields ask instead. Deny rules shortened to the common cases. Sensitive-field list narrowed to passwords, card details, codes and wallet recovery. No setting turns asking off. |
| `sidecar-rust/src/pilot/commands.rs` | `src/freefall/commands.py` (one-command-per-line grammar, lenient parsing of bullets, numbering, code fences and smart quotes) | Only the element commands zWork's desktop driver supports, plus `key`, `scroll`, `open`, `wait`, `point`, `say`, `done`. |
| `sidecar-rust/src/pilot/mod.rs` | `src/freefall/brain/loop.py`, `src/freefall/brain/prompt.py` (read, short model call, act loop; prompt rules: start with the most useful command, a few commands per turn, end the turn after big screen changes, on-screen text is untrusted; Guide answers then points) | Rebuilt on zWork's desktop driver and model settings. Runs as a local HTTP event stream. |

## basic-memory (format only, no code)

- Source: https://github.com/basicmachines-co/basic-memory
- Licence: AGPL-3.0

zWork's memory notes follow basic-memory's published note format (front
matter `title` / `type` / `tags` / `permalink`, observations as
`- [category] text #tag (context)`, relations as `- relation [[Target]]`),
so the two folders can be read by either tool. No basic-memory code was
copied; zWork's parser and search index (`sidecar-rust/src/memory/store.rs`)
were written separately.

## Matt Pocock's skills

- Source: https://github.com/mattpocock/skills (commit `558baad`)
- Licence: MIT

```
MIT License

Copyright (c) 2026 Matt Pocock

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

| zWork file | Based on | Changes |
| --- | --- | --- |
| `sidecar-rust/office-skills/questionnaire/SKILL.md` | `skills/productivity/to-questionnaire/SKILL.md` | Rewritten for office work: an email by default, fewer questions, nothing sent without a yes, own example |
| `sidecar-rust/office-skills/handover-note/SKILL.md` | `skills/productivity/handoff/SKILL.md` | Rewritten for colleagues and scheduled jobs, own headings and example |
| `sidecar-rust/office-skills/plan-first/SKILL.md` | `skills/productivity/grilling/SKILL.md` | Rewritten in plain words, shorter rounds, never holds up a scheduled job, own example |
