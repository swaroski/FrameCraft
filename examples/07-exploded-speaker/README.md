# Inside a small speaker

An exploded view: seven parts separate along one axis, labels follow, and everything returns to its exact place. The parts are keyframed with one helper pattern, `[[start, closed], [open, apart, ease], [hold, apart], [end, closed, ease]]`, staggered from the bottom up.

It uses `exploded-view`, `blueprint-callouts` and `studio-light`.

```sh
video render examples/07-exploded-speaker
video inspect examples/07-exploded-speaker --time 8
```
