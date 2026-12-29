---
name: Perfect loop
description: The last frame leads straight into the first. For GIFs, screens at events and waiting states.
category: animation
tags: [loop, seamless, gif, background]
triggers: [seamless loop, gif, endless, repeat]
engines: [2d]
license: Apache-2.0
---
# Perfect loop

## Use it
Build every motion from whole turns within the scene length. Check frame zero against the end.

## Settings
Use `sin(t/dur*tau)`; whole numbers of cycles only.

## Quality bar
- No jump at the seam.
- Something moves at every moment.

## Common mistakes
- A fade at the end to hide the seam.
