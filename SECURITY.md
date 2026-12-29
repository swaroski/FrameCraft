# Security

Report a vulnerability through [GitHub's private form](https://github.com/swaroski/FrameCraft/security/advisories/new). Please do not open a public issue for it.

## What a project can do

Treat a project from someone else as you would a program. By default it can only describe pictures and sound:

- Expressions are a small arithmetic language without loops, files or network.
- Paths in a project must stay inside its folder.
- Web scenes, Blender scripts and `command` layers are refused unless you pass `--allow-scripts`.

With `--allow-scripts`, web scenes run in a headless browser without network access and can read only the project folder. Blender scripts and `command` layers have no such limit. They run with your user's permissions, so read them first or use a container.

## Servers

`video serve` and `video studio` listen on this computer only unless you pass `--listen`. Requests need the token, which is random for each start unless you set `FRAMECRAFT_TOKEN`. There is no TLS, so put a reverse proxy in front before you expose the server.

Webhooks to private network addresses are refused unless you pass `--allow-private-webhooks`. Each one is signed with HMAC-SHA256.

Workers need `FRAMECRAFT_WORKER_TOKEN` and never run project scripts. Anyone with that token can send work to them.

## Keys

API keys are read from environment variables and sent only to the provider they belong to. `video export source` leaves out dotfiles such as `.env`.

## Agents

An agent connected through MCP can edit and render projects in its workspace folder. It cannot turn on scripts. Text inside a project, such as a data file, can contain instructions meant for your agent, so review what it does with material you did not write.
