# smr

A cross-platform disk-space viewer. It draws a folder or drive as nested boxes,
each sized by the space it takes up, so the big things stand out at a glance.

`smr` is a working name.

## Origin

This is a Rust rebuild of SpaceMonger 1.4, the freeware Windows tool Sean
Werkema wrote in 1997–2000. He published its source under the MIT licence at
<https://github.com/seanofw/spacemonger1> (commit `6a41c012`). The treemap
layout (a greedy split into two balanced lists, folder frames with a header
strip, depth-cycled colours) is ported from that source. The scanner, UI and
everything else are new.

## Layout

```
crates/smr-core/   scanner, tree model, treemap layout (no UI, unit-tested)
crates/smr-app/    desktop app (egui/eframe), binary `smr`
```

## Build

```sh
cargo build --release
cargo test --workspace
```

## Licence

MIT. See [LICENSE](LICENSE), which keeps the original SpaceMonger notice for the
ported parts.
