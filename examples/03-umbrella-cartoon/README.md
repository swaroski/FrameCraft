# The umbrella

A hand-drawn story told in 40 seconds. Both characters are stick figures from the built-in rig, redrawn six times a second so the lines wobble.

It uses `line-character`, `line-story`, `walk-cycle` and `reaction-shot`.

```sh
video render examples/03-umbrella-cartoon
```

Handing over the umbrella is two pairs of layers: each character exists once with it and once without it, and the pairs swap at 2.2 seconds.
