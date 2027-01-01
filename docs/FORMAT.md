# Project format

A project is a folder with a `project.json`. The other files are media, data, scripts and translations that it names. `schema/project.schema.json` describes every field, and editors that read JSON Schema can complete and check the file for you.

`video catalog` lists styles, motion presets, voices and other names. Agents can call `describe_format` with a layer type to get its fields.

## Top level

| Field | Holds |
| --- | --- |
| `version` | format version, now 2; older files are migrated when opened |
| `output` | `width`, `height`, `fps`, `crf`, and `variants` with other sizes |
| `style`, `brand` | a built-in look, and your own colours and fonts on top of it |
| `characters` | people that look the same in every scene |
| `assets` | media files with licence, source and author |
| `data` | tables for charts, inline or CSV, with their source |
| `audio` | narrator voice, music and ambience |
| `captions` | whether and how captions are drawn into the picture |
| `components` | your own reusable groups of layers |
| `scenes` | the film, in order |

## Styles

`video catalog styles` lists 118 looks with their colours, fonts and descriptions. Some also have a `finish`, such as film grain or scan lines, which goes on every scene that has no `effects` of its own. Write `"effects": []` on a scene to leave it off.

A style sets the palette, the type and the finish. The layers still have to draw the picture, so `chalk` gives you a green board and a hand-drawn typeface, and you add the drawings.

Every style has a skill with the same name, such as `carved-waves` or `leaded-window`. It is that style's own opening picture, with your title on it: `video skills apply carved-waves my-film`. When you make a film from a brief and choose a style, it opens with that picture. Projects that use a style name from version 0.2 or earlier, such as `ukiyoe`, still open and take the new colours.

To use a company's own look, give FrameCraft its `DESIGN.md`, the file [Open CoDesign](https://github.com/OpenCoworkAI/open-codesign) and other design tools keep a brand in:

```sh
video brand DESIGN.md my-film
```

This fills `brand.colors` and `brand.fonts` on top of the style. Layers can use the file's own colour names too, such as `primary`. If a font is not installed, the command says which one it used in its place.

## Stickers

`video catalog stickers` lists 147 small drawings, such as `coffee-mug` and `rocket`. Add one to the project with its licence filled in, then show it with an image layer:

```sh
video assets add cup --sticker coffee-mug --project my-film
```

```json
{ "id": "cup", "type": "image", "src": "cup", "width": 240, "in": { "preset": "stamp" } }
```

## Scenes

A scene has an `id`, `layers` and optionally `duration`, `narration`, `speech`, `sfx`, `transition`, `camera` and `effects`. Layers are drawn first to last. A scene without a duration lasts as long as its speech plus `pad`.

`narration` is one text for the narrator. `speech` is a list of lines with a speaker:

```json
"speech": [
  { "who": "mia", "text": "Did you move the ladder?" },
  { "who": "ben", "text": "What ladder?", "gap": 0.4 }
]
```

## Time

Write `[name]` in spoken text to mark a moment. Use it wherever a time goes: `"start": "cue:name"` or `"cue:name+0.5"`. When the voice or language changes, the picture still follows.

## Values that change

Most numbers accept one of three forms:

```json
"x": 960
"x": [[0, 200], [1.5, 960, "outCubic"]]
"y": "540 + 20*sin(t*2)"
```

The second is a list of keyframes: time, value and easing into it. The third is an expression. It can use `t` (scene seconds), `T` (film seconds), `p` (0 to 1 through the layer), `dur`, `w`, `h`, `i`, `n` and `audio('music')`.

Text layers and shapes also take `in`, `out` and `loop` with a preset name:

```json
"in": { "preset": "rise", "duration": 0.6, "by": "word", "stagger": 0.05 }
```

## Positions

`x` and `y` place the centre of a layer in pixels or percent, and `anchor` changes which point of the layer sits there. Scene `camera.x` and `camera.y` are offsets from the middle of the picture. `portrait` holds values to use instead when the film is taller than it is wide.

## Other sizes and languages

Add sizes under `output.variants` and render one with `--variant vertical`. For a translation, save `locales/de.json` as a list of edits and use `--locale de`:

```json
[
  { "op": "set", "path": "scenes.moon.narration", "value": "Zweimal am Tag steigt das Meer." },
  { "op": "set", "path": "scenes.moon.layers.title.text", "value": "Warum das Meer steigt" }
]
```

## Editing by address

Every item in a list has an id, so an edit names what it changes:

```sh
video edit tides '[{"op": "set", "path": "scenes.moon.layers.title.size", "value": 140}]'
```

The operations are `set`, `remove`, `insert`, `move` and `duplicate`. They apply together or not at all. `video history` lists revisions and `video restore` goes back to one.
