---
name: Voice request
description: Spoken words appear as they are heard, the filler drops out and the finished request gets a result card. For voice assistants and dictation apps.
category: advertising
tags: [voice, assistant, dictation, speech, interface]
triggers: [voice assistant, voice typing, dictation, speech to text, talk to the app]
engines: [2d]
license: Apache-2.0
---
# Voice request

## Use it
Show one request from speech to result. Keep the hesitation in the spoken line, because cleaning it up is what the product does.

## Settings
In `heard`, wrap the words to drop in `{muted|...}`. `meant` is the same request without them. The bars stop at 3.5 seconds, when the speaker does. If you add a recorded voice, move that time to match.

## Quality bar
- The spoken line can be read before it changes.
- The result repeats the day, name or number the speaker said.

## Common mistakes
- A spoken line that is already tidy.
- A result that does something the speaker did not ask for.
