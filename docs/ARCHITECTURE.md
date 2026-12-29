# Architecture

```mermaid
flowchart LR
  brief[Brief or script] --> agent[vf-agent: roles, skills, storyboard]
  outside[Claude Code, Codex, Gemini CLI] --> app
  agent --> core[vf-core: project.json, edits, validation]
  app[vf-app: CLI, REST, MCP, studio] --> core
  core --> media[vf-media: speech, engines, mix, encode]
  media --> render[vf-render: 2D and 3D frames]
  media --> audio[vf-audio: synthesis and mixing]
  media --> qa[vf-qa: checks and repairs]
  qa -->|edits| core
```

| Crate | Responsibility |
| --- | --- |
| `vf-core` | The project format, migrations, animated values, expressions and edit operations. It has no drawing code. |
| `vf-render` | Draws a frame. 2D runs on the CPU, 3D and shaders on the GPU through wgpu. |
| `vf-audio` | Generates music, ambience and sound effects, and mixes tracks at 48 kHz. |
| `vf-media` | Prepares a project (speech, outside engines, media files), renders chunks and encodes them. |
| `vf-qa` | Measures frames and sound, and proposes edits that fix what it finds. |
| `vf-agent` | Plans films with rules or a language model, and holds the skill library. |
| `vf-app` | The `video` program with its server and studio. |

## Frames depend only on time

A frame is a function of the project and a time. No layer keeps state from the previous frame. Physics and cloth run in fixed steps from zero and are looked up by time. This makes it possible to render chunks in any order, on several threads or computers, and to show a preview of any moment without playing up to it.

## Rendering

1. `Production::prepare` generates the speech, works out scene lengths and cue times, and runs outside engines such as Blender for the layers that use them.
2. The film is cut into chunks of up to 96 frames. Each chunk has a key: a hash of everything that can change its pixels, including the program itself.
3. Chunks with a known key come from the cache. The others are drawn in parallel, here or on workers.
4. The chunks are joined and the audio mix is added.

After an edit, only the chunks it touches are drawn again.

## One table of actions

`crates/app/src/actions.rs` lists every action with typed arguments. The command line, REST API, MCP server, studio and both SDKs are built from it. Add an action there and it appears in all of them; run `scripts/sdk.py target/release/video` to update the SDK types.

## Edits and history

Items have ids, and an edit names its target by path. A batch of edits is applied to a copy, validated, and saved only if the result is a valid project. The previous version goes to `.video/history`.

## Directing with a language model

`vf-agent` chooses crew members from the material: a film with a data table gets a data specialist, one with characters gets a character animator. Each answers with JSON that must fit a schema. Its edits go through the same validation as anyone else's, and a refused edit is sent back once with the reason.

The review loop renders small previews, runs the measured checks, applies known repairs and asks a model about what is left. It stops at the limit you set for rounds, time or cost. Scores and changes from each round are saved in `.video`.
