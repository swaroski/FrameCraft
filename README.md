# FrameCraft

FrameCraft makes videos from an editable project file. You can write that file yourself, build it in a visual studio, or ask an agent such as Claude Code, Codex or Gemini CLI to do it. The renderer is written in Rust and draws 2D animation, characters, charts, maps, maths and ray-marched 3D. Blender, Three.js, D3 and other web libraries can draw scenes in the same film.

Voices, music and sound effects are generated on your computer. No account or paid service is needed.

![Stills from the example films](docs/gallery.jpg)

## Install

On macOS and Linux:

```sh
curl -fsSL https://raw.githubusercontent.com/swaroski/FrameCraft/main/install.sh | sh
```

On Windows, in PowerShell:

```powershell
irm https://raw.githubusercontent.com/swaroski/FrameCraft/main/install.ps1 | iex
```

This downloads the `video` program, checks it, adds FFmpeg and connects Claude Code, Codex, Gemini CLI and OpenCode when they are installed. Set `FRAMECRAFT_NO_CONNECT=1` to leave your agents alone. You need a graphics driver for Vulkan, Metal or DirectX 12. `video install speech` adds the voices, and `video doctor` shows what is ready.

To build it yourself with [Rust](https://rustup.rs) 1.94 or newer:

```sh
git clone https://github.com/swaroski/FrameCraft
cd FrameCraft
cargo install --locked --path crates/app
video install ffmpeg
```

`video install web` adds the browser engine for Three.js, D3 and React scenes. `video install blender` adds Blender 4.5.

## Make a video with your agent

```sh
video connect claude codex gemini
```

Restart the agent and ask for a film: "Make a 30 second vertical video about how tides work." The agent gets FrameCraft's tools, a guide to using them and the skill library. It writes the script, builds the scenes, looks at frames and repairs what the checks find. [Agents](docs/AGENTS.md) covers Cursor, VS Code, OpenCode and any other app that supports the Model Context Protocol.

## Make a video from the command line

```sh
video create "How tides work" --with codex --duration 30 --aspect-ratio 9:16
video create --script script.txt --style chalk
video render how-tides-work
```

`--with` picks who writes the film: `claude`, `codex`, `gemini`, `openai`, `openrouter` or `local`. Claude Code, Codex and Gemini CLI use the account you are already signed in to. Without a language model, FrameCraft plans the film from your script and its own recipes.

## Work in the studio

```sh
video studio
```

The studio opens in your browser. It has a timeline, a storyboard, a code view, a property inspector, 3D camera control, quality checks and a chat with the director. It edits the same `project.json` as everything else, so changes from an agent or a text editor appear at once.

## Look at the project file

```json
{
  "version": 2,
  "title": "Tides",
  "style": "chalk",
  "scenes": [
    {
      "id": "moon",
      "narration": "Twice a day the sea climbs the harbour wall. [pull]The Moon is pulling it.",
      "layers": [
        { "id": "title", "type": "text", "text": "Why the sea rises", "size": 120, "in": { "preset": "rise" } },
        { "id": "arrow", "type": "shape", "shape": "arrow", "points": [[-200, 0], [200, 0]], "y": "70%", "start": "cue:pull", "stroke": { "width": 8 } }
      ]
    }
  ]
}
```

The scene lasts as long as its narration, and the arrow appears when the voice reaches `[pull]`.

## Example films

`examples/` holds twelve finished productions with their sources, among them a flight through a city, a perfume advertisement, a hand-drawn cartoon, a documentary on child mortality with World Bank data and a trailer. Render one with `video render examples/03-umbrella-cartoon`.

## Documentation

- [Agents and language models](docs/AGENTS.md)
- [Project format](docs/FORMAT.md)
- [Skills and how to write one](docs/SKILLS.md)
- [Rendering engines](docs/ENGINES.md)
- [REST API, SDKs, MCP and workers](docs/API.md)
- [Generating media with other services](docs/MODELS.md)
- [Architecture](docs/ARCHITECTURE.md)
- [Benchmarks](docs/BENCHMARKS.md)
- [Roadmap and what is untested](ROADMAP.md)

## Licence

Apache-2.0. Bundled fonts have [their own licences](assets/fonts/LICENSES.md), and [THIRD_PARTY.md](THIRD_PARTY.md) lists the Rust dependencies. The names and colours of 96 styles come from [Lemo-Opuscar](https://github.com/lemomo-ai/lemo-opuscar) by Lemomo (LemoLab), under [its MIT licence](library/styles.LICENSE.txt).
