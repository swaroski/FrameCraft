<p align="center">
  <a href="docs/GALLERY.md"><img src="docs/gallery/hero.webp" alt="The FrameCraft name over hills and a sun, redrawn in a different style on every beat" width="100%"></a>
</p>

<h1 align="center">Make videos by asking for them</h1>

<p align="center">
  Tell Claude Code, Codex or Gemini CLI what you want to see.<br>
  Your agent writes and directs, and FrameCraft draws, speaks and scores it on your computer.
</p>

<p align="center">
  <a href="docs/GALLERY.md"><b>Gallery</b></a> &nbsp;&nbsp;&nbsp;
  <a href="#install"><b>Install</b></a> &nbsp;&nbsp;&nbsp;
  <a href="#make-a-video"><b>Make a video</b></a> &nbsp;&nbsp;&nbsp;
  <a href="#what-is-inside"><b>What is inside</b></a> &nbsp;&nbsp;&nbsp;
  <a href="#guides"><b>Guides</b></a>
</p>

<br>

<p align="center">
<a href="library/skills/neon-street/SKILL.md"><img src="docs/gallery/readme/neon-street.webp" width="33%" alt="A 3D flight between neon buildings"></a><a href="library/skills/rainy-walk/SKILL.md"><img src="docs/gallery/readme/rainy-walk.webp" width="33%" alt="A character walking through rain"></a><a href="library/skills/map-journey/SKILL.md"><img src="docs/gallery/readme/map-journey.webp" width="33%" alt="A route drawn across a map"></a>
<a href="library/skills/area-sum/SKILL.md"><img src="docs/gallery/readme/area-sum.webp" width="33%" alt="Bars filling the area under a curve"></a><a href="library/skills/product-hero/SKILL.md"><img src="docs/gallery/readme/product-hero.webp" width="33%" alt="A perfume bottle under moving light"></a><a href="library/skills/physics-drop/SKILL.md"><img src="docs/gallery/readme/physics-drop.webp" width="33%" alt="Blocks falling into a pile"></a>
<a href="library/skills/isometric-build/SKILL.md"><img src="docs/gallery/readme/isometric-build.webp" width="33%" alt="Small buildings rising on a tile"></a><a href="library/skills/globe-spin/SKILL.md"><img src="docs/gallery/readme/globe-spin.webp" width="33%" alt="A globe turning to a city"></a><a href="library/skills/crowd-cheer/SKILL.md"><img src="docs/gallery/readme/crowd-cheer.webp" width="33%" alt="A cheering crowd"></a>
</p>

<p align="center">Nine of the 351 ready-made shots. <a href="docs/GALLERY.md">See them all</a></p>

<br>

## Whole films

Trailers, adverts, cartoons, explainers and data stories. Each picture opens a finished film's source, so you can change the words and render your own.

<p align="center">
<a href="examples/01-city-journey"><img src="docs/gallery/readme/01-city-journey.webp" width="33%" alt="First light, Meridian"></a><a href="examples/02-perfume-ad"><img src="docs/gallery/readme/02-perfume-ad.webp" width="33%" alt="Nor, eau de parfum"></a><a href="examples/03-umbrella-cartoon"><img src="docs/gallery/readme/03-umbrella-cartoon.webp" width="33%" alt="The umbrella"></a>
<a href="examples/04-black-holes"><img src="docs/gallery/readme/04-black-holes.webp" width="33%" alt="What a black hole is"></a><a href="examples/05-child-survival"><img src="docs/gallery/readme/05-child-survival.webp" width="33%" alt="The children who lived"></a><a href="examples/06-title-sequence"><img src="docs/gallery/readme/06-title-sequence.webp" width="33%" alt="The Salt Road"></a>
<a href="examples/07-exploded-speaker"><img src="docs/gallery/readme/07-exploded-speaker.webp" width="33%" alt="Inside a small speaker"></a><a href="examples/08-dialogue"><img src="docs/gallery/readme/08-dialogue.webp" width="33%" alt="Night shift"></a><a href="examples/12-scifi-trailer"><img src="docs/gallery/readme/12-scifi-trailer.webp" width="33%" alt="The Quiet Orbit"></a>
</p>

<br>

## 118 styles

One word changes the colours, the type and the finish of a whole film.

<p align="center"><a href="docs/GALLERY.md#styles"><img src="docs/gallery/readme/wall.webp" alt="The same small landscape in 96 styles, from dark to light" width="100%"></a></p>

Every style has an opening picture of its own. Ask for the style and your film starts with it, carrying your title.

<p align="center">
<a href="library/skills/carved-waves/SKILL.md"><img src="docs/gallery/readme/carved-waves.webp" width="33%" alt="A printed wave curling over a small mountain and a red sun"></a><a href="library/skills/leaded-window/SKILL.md"><img src="docs/gallery/readme/leaded-window.webp" width="33%" alt="A rose window lit from behind"></a><a href="library/skills/gouged-snow/SKILL.md"><img src="docs/gallery/readme/gouged-snow.webp" width="33%" alt="A carved cabin with one lit window in the snow"></a>
<a href="library/skills/slanted-panels/SKILL.md"><img src="docs/gallery/readme/slanted-panels.webp" width="33%" alt="Slanted comic panels with staring eyes and speed lines"></a><a href="library/skills/wireframe-deck/SKILL.md"><img src="docs/gallery/readme/wireframe-deck.webp" width="33%" alt="A turning wireframe globe"></a><a href="library/skills/sunset-figures/SKILL.md"><img src="docs/gallery/readme/sunset-figures.webp" width="33%" alt="Birds crossing a low sun above reeds"></a>
<a href="library/skills/loose-fifties/SKILL.md"><img src="docs/gallery/readme/loose-fifties.webp" width="33%" alt="A flat 1950s cat among starbursts"></a><a href="library/skills/firefly-field/SKILL.md"><img src="docs/gallery/readme/firefly-field.webp" width="33%" alt="Small lights gathering into a butterfly"></a><a href="library/skills/slanted-wedge/SKILL.md"><img src="docs/gallery/readme/slanted-wedge.webp" width="33%" alt="A red wedge driving into a black circle"></a>
</p>

<br>

## Install

macOS and Linux

```sh
curl -fsSL https://raw.githubusercontent.com/swaroski/FrameCraft/main/install.sh | sh
```

Windows, in PowerShell

```powershell
irm https://raw.githubusercontent.com/swaroski/FrameCraft/main/install.ps1 | iex
```

This installs the `video` program and FFmpeg, and connects Claude Code, Codex, Gemini CLI and OpenCode if you have them. Add the voices with `video install speech`, then run `video doctor` to see what is ready.

<details>
<summary><b>More to install, and building it yourself</b></summary>
<br>

You need a graphics driver for Vulkan, Metal or DirectX 12. Set `FRAMECRAFT_NO_CONNECT=1` before installing to leave your agents alone.

`video install web` adds Three.js, D3, React and other web libraries, and needs Node.js 20 or newer. `video install blender` adds Blender 4.5.

To build with [Rust](https://rustup.rs) 1.94 or newer:

```sh
git clone https://github.com/swaroski/FrameCraft
cd FrameCraft
cargo install --locked --path crates/app
video install ffmpeg
```

</details>

<br>

## Make a video

### Ask your agent

```sh
video connect claude codex gemini
```

Restart the agent and say what you want:

> Make a 30 second vertical video about how tides work.

It writes the script, builds the scenes, looks at its own frames and repairs what the checks find. It runs on the Claude, ChatGPT or Google account you are already signed in to. [Cursor, VS Code, OpenCode and others](docs/AGENTS.md) connect the same way.

### Or use one command

```sh
video create "How tides work" --with codex --duration 30 --aspect-ratio 9:16
```

`--with` takes `claude`, `codex`, `gemini`, `openai`, `openrouter` or `local`, for a model on your own computer. Leave it out and FrameCraft plans the film from your script without any AI.

### Or do it by hand

```sh
video studio
```

<p align="center"><img src="docs/gallery/readme/studio.webp" alt="The studio with a cartoon open: the picture and timeline in the middle, skills on the left and properties on the right" width="100%"></p>

The studio opens in your browser. It edits the same file as your agent, so you can take over at any point and hand it back.

When you ask the Director for a change, the studio shows the new picture next to a list of edits. Tick the ones you want and press Keep. Until then nothing is saved. Lock a layer, scene, character or sound track, and the Director, automatic repair and agents connected over MCP leave it alone.

<br>

## Every film is a text file

```json
{
  "version": 2,
  "title": "Tides",
  "style": "chalk",
  "scenes": [{
    "id": "moon",
    "narration": "Twice a day the sea climbs the harbour wall. [pull]The Moon is pulling it.",
    "layers": [
      { "id": "title", "type": "text", "text": "Why the sea rises",
        "size": 120, "in": { "preset": "rise" } },
      { "id": "arrow", "type": "shape", "shape": "arrow", "start": "cue:pull",
        "points": [[-200, 0], [200, 0]], "y": "70%", "stroke": { "width": 8 } }
    ]
  }]
}
```

<p align="center"><img src="docs/gallery/readme/tides.webp" alt="The frame this file makes: the title Why the sea rises in chalk, with an arrow under it" width="100%"></p>

The arrow appears when the voice reaches `[pull]`. Change the voice or translate the film, and the picture still follows.

<br>

## What is inside

| | What you get |
| :-- | :-- |
| **Pictures** | 2D animation, talking characters, charts, maps, maths, physics and lit 3D |
| **Sound** | 53 voices, 16 kinds of music, 54 effects and 15 backgrounds, all made on your computer and mixed for you |
| **Engines** | Blender, Three.js, D3, Lottie, your own shaders and 3D models, together on one timeline |
| **Checks** | `video check` finds faults in the finished film and repairs what it can |
| **Output** | MP4, HEVC, WebM, MOV, GIF and PNG, in wide, vertical and square, with subtitles |
| **For developers** | REST API, MCP server, TypeScript and Python clients, and render workers |

Nothing here needs a paid service. If you want one, [OpenRouter, OpenAI, Higgsfield, Replicate and fal](docs/MODELS.md) can add generated pictures and video. A video model can film a shot that starts from a frame of your own project.

<br>

## Guides

**Start** &nbsp; [Gallery](docs/GALLERY.md) · [Agents and models](docs/AGENTS.md) · [Skills](docs/SKILLS.md)<br>
**Build** &nbsp; [Project format](docs/FORMAT.md) · [Engines](docs/ENGINES.md) · [Generated media](docs/MODELS.md) · [API and SDKs](docs/API.md)<br>
**Project** &nbsp; [Architecture](docs/ARCHITECTURE.md) · [Benchmarks](docs/BENCHMARKS.md) · [Roadmap and what is untested](ROADMAP.md)

## Licence

Apache-2.0. Bundled fonts have [their own licences](assets/fonts/LICENSES.md), and [THIRD_PARTY.md](THIRD_PARTY.md) lists the Rust dependencies.
