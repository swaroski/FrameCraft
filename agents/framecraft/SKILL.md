---
name: framecraft
description: Make, edit, check and render videos with FrameCraft. Use when the user asks for a video, animation, explainer, trailer, ad, title sequence, animated chart, captions, voice-over or a change to a FrameCraft project.json.
---
# Making videos with FrameCraft

FrameCraft turns an editable `project.json` into a film. Use the `framecraft` MCP tools when they are connected. Otherwise run the `video` program; `video call <tool> '<json>'` runs any tool below and `video --json` prints JSON.

You are the director. Write the script and choose the shots yourself, and use the tools to build and look at them. `create_video` and `direct` ask a second language model to do that work, so skip them unless the user wants it.

## Order of work

1. Write the narration first. Aim for 2.3 spoken words per second and one idea per scene.
2. Call `new_project` with a style and a shape such as `9:16`. If a skill has the same name as the style, such as `ukiyoe` or `transit-map`, use it for the opening. It is that style's own picture with your title on it. If the user has a `DESIGN.md` for their brand, pass it to `import_brand`.
3. For each scene, `search_skills` with what the shot has to do, read the best one with `get_skill`, then `apply_skill` with your words as params.
4. Set each scene's `narration`. Leave `duration` out so the scene fits the voice. Mark moments in the text with `[name]` and start layers at `cue:name`.
5. Look before you go on. `storyboard` shows the whole film and `inspect_frame` shows one moment with the position of every layer.
6. Run `check` and fix every error. `check` with `fix` repairs the simple ones.
7. Call `render`, then `wait_job` until it ends. Tell the user where the file is.

## Rules that prevent most mistakes

- Call `describe_format` with the layer types you plan to write before you write layers by hand. Unknown fields are refused.
- Change things with `edit_project` and paths such as `scenes.intro.layers.title.text`. It keeps history, so `restore` can undo any step.
- `x` and `y` are the centre of a layer. `camera.x` and `camera.y` are offsets from the middle.
- One entrance per layer, and one main movement per scene.
- Keep captions and titles off faces and bright detail. Put a `plate` behind text on busy pictures.
- Every number in a chart needs a source in `data`. Do not invent figures.
- For a small icon or sticker, look in `catalog` with kind `stickers`, then call `add_asset` with `sticker`.
- Assets need a licence. Do not add music, pictures or characters the user has no right to use.
- Scripts, web scenes and Blender files run code. They need `--allow-scripts`, which only the user can give.

## Common requests

| Request | Start with |
| --- | --- |
| Explainer | `question-hook`, `line-story`, `flow-diagram` |
| Product film | `product-hero`, `macro-shot`, `end-card` |
| Social clip | `caption-karaoke`, `problem-solution`, shape `9:16` |
| Data story | `bar-race`, `map-journey`, `big-number` |
| Cartoon | `line-character`, `dialogue-two`, `walk-cycle` |
| Trailer | `cold-open`, `fly-through`, `beat-cuts` |
