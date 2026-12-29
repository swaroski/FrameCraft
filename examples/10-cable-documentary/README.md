# The line under the sea

A documentary that uses five engines in one timeline:

| Scene | Engine | What it draws |
| --- | --- | --- |
| `sea`, `end` | built-in 3D | ocean surface and sea floor |
| `first`, `ship` | built-in 2D | map, ship and crew |
| `cut` | Blender Cycles | the cable cut open |
| `light` | Three.js | light inside the fibre |
| `growth` | D3 | capacity on a logarithmic axis |

Blender and the web engine are separate tools. `video doctor` shows whether they are installed, and `video install blender` adds the tested version. The web scenes run code from this folder, so rendering asks for permission:

```sh
video render examples/10-cable-documentary --allow-scripts
```

Facts used: the 1858 message had 98 words and took 16 hours. Light in glass travels at about 200,000 km/s, and New York to London is about 5,570 km. TAT-8 opened in 1988 at 280 Mbit/s and Dunant in 2021 at 250 Tbit/s. The International Cable Protection Committee reports roughly 150 to 200 faults a year. The voyage in the `ship` scene is an illustration.

It uses `map-journey`, `cutaway-layers`, `line-story` and `time-passing`.
