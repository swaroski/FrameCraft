# Why the area is πr²

A geometric argument in about 50 seconds. Sixteen rings straighten into strips. Each ring keeps its length while its curvature goes to zero, so the motion is exact: a point at distance `s` along a ring of curvature `k` sits at `(sin(k s)/k, (1 - cos(k s))/k)`.

It uses `function-plot`, `area-sum` and `equation-steps`.

```sh
video render examples/11-circle-area
video inspect examples/11-circle-area --time 14
```
