---
name: Pop-up town
description: Hills, houses, trees and a boat fold up from a printed page, and the windows light at the end. For stories, places and handmade brands.
category: design
tags: [paper, pop-up, craft, 3d, title, opening, town]
triggers: [pop-up town, papercraft, paper world, paper diorama, folding paper, handmade]
engines: [gpu-3d]
license: Apache-2.0
---
# Pop-up town

## Use it
Show the flat page first, then let the scene stand up from back to front. Use it to open a story or to introduce a place.

## Settings
Every piece turns on its own crease, from -88 degrees to 0. To delay a piece, move the same time in its `pos` and `rot`. A scene can hold 16 different outlines, and copies of one outline are free, so make more trees with `scale`. Keep the cards of one house in one group, because the renderer skips distant groups and the film renders faster. The windows light at 4.4 seconds.

## Quality bar
- Each card stays joined to the page along its bottom edge as it rises.
- The name stands clear of the houses.

## Common mistakes
- Raising everything at once, which hides the folds.
- Shiny materials. Card is matt.
