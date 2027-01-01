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
- `openrouter-omni`, `openrouter-grok`, `openrouter-seedance`, `openrouter-muse` and `openrouter-image` all use `OPENROUTER_API_KEY` from [OpenRouter](https://openrouter.ai/settings/keys). OpenRouter charges you for each result. The next section shows what they can do.
- `higgsfield-soul` makes pictures and `higgsfield-kling` makes video clips from text. Both use `HF_API_KEY_ID` and `HF_API_KEY_SECRET` from [Higgsfield's console](https://console.higgsfield.ai), and Higgsfield charges you for each one. They do not take a starting picture.
- Replicate (`REPLICATE_API_TOKEN`) and fal (`FAL_KEY`) are set up as providers. You add the models you want.

## Film a shot

A video model can start from a picture, and that picture can come from your own film. `film@4` is the film at 4 seconds, with your text, colours and layout.

```sh
video generate openrouter-omni "The camera pushes in slowly while steam rises" --project my-film --input start=film@4 --asset shot-1
video generate openrouter-omni "They lift the cup and smile" --project my-film --input start=shot-1 --asset shot-2
```

The second command continues the first shot, because a clip given as `start` lends its last frame. Add `end` to choose the last picture too.

To keep a person or product the same in every shot, make one good picture of them with `openrouter-image`. Then give it as `reference` to `openrouter-muse`, or to `openrouter-image` for a new still that you use as a `start`. `reference2` to `reference4` take more pictures.

Put the finished clip in a `video` layer and keep titles, charts and captions as FrameCraft layers on top, so the words stay sharp and you can still edit them.

| Model | Length | Takes | Price |
| --- | --- | --- | --- |
| `openrouter-omni` | 3 to 15 s | `start`, `end` | $0.02 a second at 360p, $0.07 at 720p |
| `openrouter-grok` | 1 to 15 s | `start` | $0.02 a second at 480p, $0.03 at 720p, and $0.01 for a `start` |
| `openrouter-seedance` | 4 to 30 s | `start`, `end` | about $0.10 a second at 720p |
| `openrouter-muse` | 4 to 30 s | `reference` to `reference4` | $0.08 a second |
| `openrouter-image` | a still | `reference` to `reference4` | about $0.05 at 1K |

These are OpenRouter's prices from December 2026. The studio shows the price for your settings before you press Generate, and `maxCost` refuses anything above your limit. If the connection drops while a clip is being made, run the same command again: FrameCraft collects the clip you already paid for.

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

`library/models.json` shows every field, including how to describe a provider with another API. In a request `body`, `"$name"` places one setting or input, `"*": "$input"` adds the rest, and a part whose input is missing is left out.

Keys are read from environment variables. FrameCraft does not write them, or the bodies of requests, to its logs.
