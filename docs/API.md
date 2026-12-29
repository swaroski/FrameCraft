# REST API, SDKs, MCP and workers

The command line, REST API, studio and MCP server run the same actions. `video call` lists them with their schemas.

## REST

```sh
export FRAMECRAFT_TOKEN=$(openssl rand -hex 24)
video serve ~/films --listen 127.0.0.1:7717
```

```sh
curl -s localhost:7717/api/run/render?wait=50 \
  -H "Authorization: Bearer $FRAMECRAFT_TOKEN" \
  -H "Content-Type: application/json" \
  -d '{"project": "tides", "format": "mp4"}'
```

| Path | Use |
| --- | --- |
| `POST /api/run/{action}` | run an action; long ones return a job with status 202 |
| `GET /api/jobs/{id}` | progress and result |
| `DELETE /api/jobs/{id}` | cancel |
| `GET /api/frame` | one frame as PNG |
| `PUT /api/upload` | add a media file |
| `GET /files/{path}` | download a finished file |
| `GET /api/openapi.json` | OpenAPI description |
| `GET /health`, `GET /metrics` | monitoring; metrics are in Prometheus format |

`?wait=50` waits up to 50 seconds before it returns the job. `?webhook=https://...` posts the finished job to your address, signed in `X-FrameCraft-Signature` with HMAC-SHA256 and the token as key. Addresses in private networks are refused unless the server runs with `--allow-private-webhooks`.

## TypeScript

```ts
import { film, FrameCraft, keys, layer, scene } from 'framecraft-video'

const fc = await FrameCraft.local('films')
await fc.newProject({ project: 'hello' })
await fc.writeProject({
  project: 'hello',
  content: film({
    title: 'Hello',
    scenes: [scene('one', { duration: 3, layers: [layer('text', 't', { text: 'Hello', y: keys([0, 700], [0.6, 540, 'outCubic']) })] })],
  }),
})
const { path } = await fc.render({ project: 'hello' }, { onProgress: j => console.log(j.stage, j.done, j.total) })
fc.close()
```

The compiler checks layer types and their fields. `FrameCraft.local` starts a private server; `new FrameCraft({ url, token })` uses one that is already running.

## Python

```python
from framecraft import FrameCraft

with FrameCraft.local("films") as fc:
    film = fc.create_video(prompt="How tides work", script=open("script.txt").read())
    print(fc.render(film["project"])["path"])
```

The Python client uses only the standard library. Both packages are in `sdk/` and are not on npm or PyPI yet:

```sh
pip install ./sdk/python
cd sdk/typescript && npm install && npm run build
```

## MCP

`video mcp [folder]` speaks the Model Context Protocol on standard input and output. `video connect` registers it, see [AGENTS.md](AGENTS.md). Work that takes longer than 45 seconds continues as a job, and the agent follows it with `wait_job`.

## Workers

Other computers can help with a render:

```sh
FRAMECRAFT_WORKER_TOKEN=a-long-secret video worker --listen 0.0.0.0:7718     # on the helper
FRAMECRAFT_WORKER_TOKEN=a-long-secret video render tides --workers http://192.168.1.20:7718
```

The film is split into chunks of up to 96 frames. A worker must run the same build of FrameCraft, or it is left out. If one stops answering, the chunk is rendered again elsewhere. Scenes that need project scripts, Blender or the web engine are prepared on your computer first. Traffic is plain HTTP, so use a private network or a tunnel.

The `Dockerfile` builds a server image, and `compose.yaml` starts one server with two workers.
