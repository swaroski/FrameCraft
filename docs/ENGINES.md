# Rendering engines

Every layer names its engine through its `type`. Layers from different engines share one timeline, camera, colour treatment and sound track.

| Engine | Layer types | Needs |
| --- | --- | --- |
| 2D | text, shape, image, chart, map, plot, math, character, particles, physics, cloth and others | nothing |
| 3D | `world` | a graphics driver |
| Shader | `shader`, your own WGSL | a graphics driver |
| Web | `web`, with Three.js, React Three Fiber, PixiJS, Konva, Two.js, Zdog, Anime.js, D3, ECharts, Matter.js, Rapier or Lottie | `video install web` |
| Blender | `blender`, from a scene in the project, a `.blend` file or a Python script | `video install blender` |
| Program | `command`, any program that writes frames, such as Manim | that program |
| Generated media | `generated` | a provider, see [MODELS.md](MODELS.md) |
| Video files | `video` | ffmpeg |

## Web scenes

A web scene exports a function that prepares the page and returns another that draws one moment:

```ts
import * as THREE from "three";
import { width, height, props } from "video";

export default () => {
  // Build the scene here.
  return (t: number) => {
    // Draw the picture for scene second t.
  };
};
```

```json
{ "id": "globe", "type": "web", "src": "web/globe.ts", "libs": ["three"], "props": { "color": "#ff8844" } }
```

Draw from `t` alone. Frames are drawn out of order and on several pages at once, so anything you add up from frame to frame will be wrong. Timers and CSS animations follow the film's clock, and the page has no network.

React files can use `useCurrentFrame`, `useVideoConfig`, `interpolate`, `spring`, `Sequence` and `AbsoluteFill`. FrameCraft has its own implementation of these. It covers common Remotion compositions and contains no Remotion code.

## Libraries that are not included

GSAP's licence is not an open source licence. p5.js is LGPL-2.1. Remotion asks larger companies to buy a licence. You can install any of them in your own project folder and import them from a web scene if their terms suit you.

## 3D worlds

A `world` layer describes solids, materials, lights, sky and a camera. FrameCraft turns it into a shader that marches rays through the scene, with soft shadows, reflections, refraction, depth of field, motion blur, fog and bloom. `samples` sets quality; `--samples 0.3` makes a quick look.

### Your own models

Use the `mesh` shape for a `.glb`, `.obj` or `.stl` file:

```json
{ "id": "chair", "shape": "mesh", "src": "assets/chair.glb", "size": [1, 1.2, 1], "material": "oak" }
```

The model is centred and scaled to fit `size`. It takes one of the world's materials and works like any other solid: you can cut it, repeat it or turn it to glass. Colours and textures from the file are ignored, and a rigged model keeps its rest pose. `.stl` files often have Z pointing up; set `"rot": [-90, 0, 0]` to stand them upright.

FrameCraft stores a model as a grid with 155 steps along its longest side, so finer detail is lost and sharp edges become slightly round. Use a `blender` or `web` layer when you need textures, bone animation or fine detail. If a model is an open surface such as a leaf or a sheet of paper, give it a `shell` thickness of at least 0.03 for a model 2 units long.

## Permission to run code

`web`, `blender` scripts and `command` run code from the project folder. FrameCraft refuses unless you pass `--allow-scripts`. See [SECURITY.md](../SECURITY.md).

## Add an engine

`crates/media/src/engine.rs` is the place where layers that need another program become frames or files. An engine receives the layer, the size, the frame times and a cache folder. It returns pictures. Hash everything that affects the result, so that an unchanged layer is never drawn twice.
