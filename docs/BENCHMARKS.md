# Benchmarks

Full first renders at the project's own size, with an empty frame cache. The computer has 12 CPU threads and an NVIDIA RTX 2070, and runs Linux under WSL2. Other work ran on it at the same time, so expect shorter times on an idle machine.

| Film | Contents | Length | Render time |
| --- | --- | --- | --- |
| `03-umbrella-cartoon` | 2D characters | 30.2 s | 110 s |
| `05-child-survival` | charts and maps | 60.7 s | 197 s |
| `02-perfume-ad` | 3D at 36 samples per pixel, 24 fps | 19.7 s | 740 s |

To measure your own film, clear the cache first:

```sh
video cache my-film --clear
time video render my-film
```
