# Roadmap

## Working and tested on Linux

- Project format with migrations, validated edits, history and restore
- 2D, charts, maps, maths, characters, physics and ray-marched 3D
- Import of GLB, OBJ and STL models into the built-in 3D engine
- Generated voices, music and sound effects, with captions and ducking
- MP4, HEVC, WebM, MOV, GIF, PNG and WAV output, subtitles, stems and a playable page
- Quality checks and automatic repair of simple faults
- 208 skills, each rendered and checked, and 10 starter templates
- Command line, REST API, MCP server, studio, TypeScript and Python clients
- Render workers with output identical to a local render
- `video connect` for Claude Code, Codex, Gemini CLI, OpenCode and Cursor
- A film made by Claude Code through the MCP server, from a request in plain words
- 118 styles

## Working and tested on Windows 11

- The test suite, the installer, voices, 3D on the graphics card, rendering, quality checks, the MCP server and the studio's server. This was a cross-compiled build; the one GitHub makes has not passed yet.

## Built, with testing left to do

- Directing through Claude Code, Codex and Gemini CLI has run against stand-in programs. The real programs accepted the options and stopped at sign-in, because no paid request was made.
- The Claude, OpenAI, Gemini and OpenRouter APIs, Replicate, fal, Higgsfield and ComfyUI have not been called live.
- `02`, `03`, `05`, `06`, `07`, `08`, `09` and `11` of the example films have been rendered in full. The other four have been checked and viewed as stills.
- `video connect vscode`, the Dockerfile, `compose.yaml` and the release workflow have not been run.
- FrameCraft compiles on macOS, but its tests have not passed there yet. The voices and Blender have not been tried on macOS or 64-bit Arm Linux.
- `install.sh` and `install.ps1` need a published release. They have been tested with a local copy of one.
- Web scenes have not been tried on Windows.

## Planned

- Cloud queues and object storage for large render farms
- Packages on npm, PyPI and crates.io
- A Motion Canvas adapter
