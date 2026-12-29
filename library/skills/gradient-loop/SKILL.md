---
name: Loopable background
description: A slow colour field that returns to its first frame. For backgrounds behind speech or screens.
category: motion-graphics
tags: [background, loop, ambient, gradient]
triggers: [background, loop, calm, backdrop, wallpaper]
engines: [2d]
license: Apache-2.0
---
# Loopable background

## Use it
Drive all motion with whole turns of the duration so the loop closes.

## Settings
Expressions use `t/dur*tau`.

## Quality bar
- The last frame matches the first.
- Text over it keeps 4.5:1 contrast.

## Common mistakes
- Noise driven by plain time, which jumps at the loop.
