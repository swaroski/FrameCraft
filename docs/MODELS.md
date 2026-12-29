# Generating media with other services

FrameCraft can ask outside models for pictures, video, speech or sound. This is optional.

```sh
video models
video generate openai-image "A lighthouse in fog" --project my-film --asset lighthouse
```

`video models` lists what is ready and which key is missing. Results are saved in the project with the request that made them, and the same request is not paid for twice.

These come with FrameCraft:

- `upscale`, `interpolate` and `key-background` run on your computer with ffmpeg.
- `comfyui-image` uses a ComfyUI server on your computer.
- `openai-image` and `openai-speech` use `OPENAI_API_KEY`.
- `higgsfield-soul` makes pictures and `higgsfield-kling` makes video clips from text. Both use `HF_API_KEY_ID` and `HF_API_KEY_SECRET` from [Higgsfield's console](https://console.higgsfield.ai), and Higgsfield charges you for each one. They do not take a starting picture yet.
- Replicate (`REPLICATE_API_TOKEN`) and fal (`FAL_KEY`) are set up as providers. You add the models you want.

## Add a model

Put it in `~/.config/framecraft/models.json`. The command line, the studio form and the agents all read it from there.

```json
{
  "models": {
    "my-video": {
      "provider": "replicate",
      "remote": "OWNER/MODEL",
      "task": "video",
      "about": "Text to video, about 5 seconds",
      "params": { "seconds": { "type": "integer", "min": 2, "max": 10, "default": 5 } },
      "license": "See the model page"
    }
  }
}
```

`library/models.json` shows every field, including how to describe a provider with another API.

Keys are read from environment variables. FrameCraft does not write them, or the bodies of requests, to its logs.
