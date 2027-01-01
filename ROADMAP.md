# Roadmap

## Working and tested on Linux

- Project format with migrations, validated edits, history and restore
- 2D, charts, maps, maths, characters, physics and ray-marched 3D
- Import of GLB, OBJ and STL models into the built-in 3D engine
- Generated voices, music and sound effects, with captions and ducking
- MP4, HEVC, WebM, MOV, GIF, PNG and WAV output, subtitles, stems and a playable page
- Quality checks and automatic repair of simple faults
- 351 skills, each rendered and checked, and 10 starter templates
- Command line, REST API, MCP server, studio, TypeScript and Python clients
- Render workers with output identical to a local render
- `video connect` for Claude Code, Codex, Gemini CLI, OpenCode and Cursor
- A film made by Claude Code through the MCP server, from a request in plain words
- 118 styles, each with an opening picture of its own
- Films directed from a brief by Codex, Gemini CLI, the Gemini API and OpenRouter
- All twelve example films rendered from start to end
- The same tests and the installers on GitHub's Linux, macOS and Windows computers

## Working and tested on Windows 11

- The test suite, the installer, voices, 3D on the graphics card, rendering, quality checks, the MCP server and the studio's server.

## Built, with testing left to do

- Directing from a brief with `--with claude` has only run against a stand-in program.
- The Claude and OpenAI APIs, Replicate, fal, Higgsfield and ComfyUI have not been called live.
- `video connect vscode`, the Dockerfile and `compose.yaml` have not been run.
- The voices and Blender have not been tried on macOS or 64-bit Arm Linux.
- The published installers have been run on Linux and Windows 11, and not yet on a Mac.
- Web scenes have not been tried on Windows.

## Planned

- Cloud queues and object storage for large render farms
- Packages on npm, PyPI and crates.io
- A Motion Canvas adapter
