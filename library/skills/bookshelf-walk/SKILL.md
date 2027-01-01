---
name: Bookshelf walk
description: The camera passes along a shelf until one book slides out and turns to show its cover. For books, courses, archives and choosing one of many.
category: cinematography
tags: [books, library, shelf, 3d, title, reveal]
triggers: [bookshelf, library, book cover, reading list, pick a book, collection]
engines: [gpu-3d, 2d]
license: Apache-2.0
---
# Bookshelf walk

## Use it
Use the named spines for related titles, so the walk tells people what kind of shelf this is.

## Settings
`cover` is the colour of the chosen book. It leaves the shelf at 2.9 seconds and its title appears at 5.2. Keep `cover` dark, because the title is pale.

## Quality bar
- The chosen book is visible on the shelf before it moves.
- The cover faces the camera before its title appears.

## Common mistakes
- A title of more than five words, which fills the cover.
- Moving the camera again after the title is up.
