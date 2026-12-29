# Contributing

## Set up

```sh
cargo build --release
target/release/video install ffmpeg
cargo test --release
```

The SDKs have their own tests:

```sh
export VIDEO=$PWD/target/release/video
(cd sdk/python && python3 -m unittest discover tests)
(cd sdk/typescript && npm install && npm test)
```

## Before you open a pull request

- `cargo test --release` passes.
- `scripts/sdk.py target/release/video --check` passes. Run it without `--check` after you change an action or the project format.
- `scripts/licenses.py --check` passes. Run it without `--check` after you change a dependency.
- A visual change comes with a frame from before and after.

## Rules for renderer code

A frame may depend only on the project and the time. Do not read the clock, use an unseeded random number or keep state between frames. If you change the project format so that older files no longer load, raise `VERSION` in `crates/core/src/project.rs` and add a migration with a test.

## Skills and templates

See [docs/SKILLS.md](docs/SKILLS.md). A new skill must pass `video skills test`. Look at its frames too, because the checks cannot tell whether a shot looks good.

## Licences

Contributions are accepted under Apache-2.0. Only add media, fonts or code whose licence allows redistribution, and record the source.
