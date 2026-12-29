# First light, Meridian

A 34 second flight through an invented city: a dawn approach, a run down a street full of traffic, and a climb around a tower. All three shots are 3D worlds described in `project.json`; nothing is modelled or filmed elsewhere.

It uses the skills `volumetric-haze`, `fly-through`, `crane-shot` and `title-card`.

```sh
video render examples/01-city-journey
video render examples/01-city-journey --variant vertical
video check examples/01-city-journey
```

The camera paths are in `scenes.*.layers.world.camera`. Raise `samples` for cleaner fog, or render with `--samples 0.3` while you change things.
