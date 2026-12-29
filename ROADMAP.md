# Roadmap

## Working and tested on Linux

- Project format with migrations, validated edits, history and restore
- 2D, charts, maps, maths, characters, physics and ray-marched 3D
- Generated voices, music and sound effects, with captions and ducking
- MP4, HEVC, WebM, MOV, GIF, PNG and WAV output, subtitles, stems and a playable page
- Quality checks and automatic repair of simple faults
- 208 skills, each rendered and checked, and 10 starter templates
- Command line, REST API, MCP server, studio, TypeScript and Python clients
- Render workers with output identical to a local render
- `video connect` for Claude Code, Codex, Gemini CLI, OpenCode and Cursor

## Built, with testing left to do

- Directing through Claude Code, Codex and Gemini CLI has run against stand-in programs. The real programs accepted the options and stopped at sign-in, because no paid request was made.
- The Claude, OpenAI, Gemini and OpenRouter APIs, Replicate, fal and ComfyUI have not been called live.
- `02`, `03` and `05` of the example films have been rendered in full. The other nine have been checked and viewed as stills.
- `video connect vscode`, the Dockerfile, `compose.yaml` and the GitHub workflows have not been run.
- macOS and Windows builds have not been tried.

## Planned

- Mesh import for the built-in 3D engine
- Cloud queues and object storage for large render farms
- Packages on npm, PyPI and crates.io
- A Motion Canvas adapter
