# Agents and language models

There are two ways to use a language model. Your agent can drive FrameCraft, or FrameCraft can ask a model to write the film.

## Your agent drives FrameCraft

```sh
video connect claude          # Claude Code
video connect codex           # Codex
video connect gemini          # Gemini CLI
video connect opencode
video connect cursor
video connect vscode          # writes .vscode/mcp.json in the current folder
video connect other           # prints settings to paste
```

For the first four, the command calls the agent's own `mcp add` and copies a guide to its skills folder: `~/.claude/skills/framecraft` for Claude Code and `~/.agents/skills/framecraft` for the others. For Cursor and VS Code it adds one entry to the settings file and leaves the rest alone.

Claude Code can also install the guide and tools as a plugin, once the `video` program is on your path:

```
/plugin install framecraft --marketplace swaroski/FrameCraft
```

[T3 Code](https://github.com/pingdotgg/t3code) runs the Claude Code and Codex you already have, with their settings, so `video connect claude codex` covers it too. You can then ask for a film from its desktop, web or phone app.

The agent works in the folder where you start it. To always use one workspace, add `--folder ~/films`.

Restart the agent and ask for a video. Some requests to try:

- "Make a 40 second explainer about black holes for a 12 year old."
- "Turn data/sales.csv into a vertical video with a bar race. Cite the file."
- "In project tides, make the second scene slower and check it for errors."

Agents can preview, check and render without extra permission from FrameCraft. They cannot let a project run its own scripts. Start the server yourself with `video mcp --allow-scripts` for that.

## FrameCraft asks a model

`video create` and `video direct` send the work to a model and check every answer before using it.

```sh
video create "Why bridges sway" --with codex
video direct bridges "Move the title up and make the ending calmer" --with claude
video create "Why bridges sway" --with openai --model MODEL_NAME
```

| `--with` | What it uses |
| --- | --- |
| `claude` | Claude's API when a key is set, otherwise the Claude Code program |
| `claude-code` | the Claude Code program, with the account you signed in to |
| `codex` | the Codex program |
| `gemini` | Gemini's API when `GEMINI_API_KEY` is set, otherwise the Gemini CLI |
| `gemini-cli` | the Gemini CLI program |
| `openai` | `OPENAI_API_KEY` and `--model` |
| `openrouter` | `OPENROUTER_API_KEY` and `--model` |
| `local` | a server with the chat completions format, such as Ollama or llama.cpp |
| `command` | a program of your own |

`video doctor` shows which of these are ready. In the studio, choose one at the top of the Director panel.

### Approve edits first

The studio lists the edits a model suggests and saves only the ones you keep. `video direct` saves straight away. To get the same list from a script, set `propose`:

```sh
video call direct '{"project": "bridges", "message": "Make the title bigger", "propose": true}'
```

The answer has the edits in `ops`. Pass them to `inspect_frame` to see the result, and to `edit_project` to save them.

### Lock what is finished

Press the lock on a layer, or select a scene, character or sound track and press Lock. This sets `"locked": true` in the project. `create`, `direct`, `check --fix` and every MCP tool then refuse to change, move or remove that item, or to unlock it. Locking a scene also locks its layers.

You can still change locked items yourself in the studio, with the `video` commands and through the REST API. An agent that runs `video edit` in a terminal counts as you, so connect it over MCP if you rely on locks.

Claude Code, Codex and Gemini CLI run in an empty temporary folder, without permission to change files. Your use counts towards your plan with that provider.

To use Claude's API, sign in or set a key:

```sh
ant auth login   # or set ANTHROPIC_API_KEY, ant CLI: https://platform.claude.com/docs/en/cli-sdks-libraries/cli/quickstart
```

The default model there is `claude-opus-5-6`, which needs an organization with 30-day data retention. If it declines a request, the API may answer with another Claude model.

## Settings

`~/.config/framecraft/agent.json` holds your defaults:

```json
{
  "provider": "local",
  "url": "http://localhost:11434/v1",
  "model": "MODEL_NAME",
  "roles": { "critic": "SMALLER_MODEL" },
  "prices": { "MODEL_NAME": [0.5, 1.5] }
}
```

`roles` gives a crew member its own model, and `video catalog roles` lists them. `prices` is dollars per million tokens in and out; `--max-cost` needs it for models FrameCraft has no price for. The variables `FRAMECRAFT_LLM`, `FRAMECRAFT_LLM_MODEL` and `FRAMECRAFT_LLM_URL` override the file. Set `key_env` to the name of a variable when a local server needs a key.

For `command`, give the program and its arguments:

```json
{ "provider": "command", "command": ["my-agent", "--model", "{model}", "--folder", "{dir}"] }
```

The request arrives on standard input. Pictures are in `{dir}`, which is also the current folder. The program prints one JSON object.
