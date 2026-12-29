# Skills

A skill is a tested recipe for one kind of shot. Each has a guide for people and agents, a scene that renders, and named settings.

```sh
video skills search "compare two numbers"
video skills show compare-two
video skills apply compare-two my-film --set left="Rail" --set right="Road"
```

`apply` adds the scene to your project, where you can edit every part of it.

## Write a skill

```sh
video skills create neon-sign --project my-film --scene intro
```

This copies the scene `intro` into `my-film/skills/neon-sign/` as two files. `example.json` has the scene, its settings and anything it needs from the project:

```json
{
  "params": {
    "words": { "default": "Open late", "about": "Text on the sign, up to 3 words", "slot": "title" }
  },
  "project": { "style": "neon" },
  "scene": { "duration": 4, "layers": [{ "id": "sign", "type": "text", "text": "{{words}}", "size": 180 }] }
}
```

`slot` tells the planner which words belong there. Leave it out for settings that are not text.

`SKILL.md` starts with the fields search uses and continues with the guide:

```markdown
---
name: Neon sign
description: Glowing tube letters that flicker on. For openings and late-night moods.
category: motion-graphics
tags: [neon, sign, title]
triggers: [neon sign, glowing title]
engines: [2d]
license: Apache-2.0
---
# Neon sign

## Use it
## Settings
## Quality bar
## Common mistakes
```

`triggers` are phrases a person would say. The four sections are required.

## Test and publish

```sh
video skills test neon-sign --project my-film
video skills publish neon-sign --project my-film
```

`test` checks the guide, renders the example and runs the quality checks on it. `publish` tests again and copies the skill to `~/.config/framecraft/skills`, where every project finds it. To add one to FrameCraft itself, put the folder in `library/skills`, draw its gallery clip with `python3 scripts/gallery.py target/release/video neon-sign` and open a pull request.
