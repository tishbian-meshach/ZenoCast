# Vendored crates

Copied unmodified (apart from `Cargo.toml`, which drops the upstream workspace settings,
dev-dependencies and examples) from [storytold/craft-libs](https://github.com/storytold/craft-libs)
at revision `8fa4db64a9bb943520259ea95331a303ba788f21`, the revision EffectCraft pins.

| Crate | Upstream path | License |
|---|---|---|
| `craft-aep` | `crates/aep` | MIT OR Apache-2.0 |
| `craft-psd` | `crates/psd` | MIT OR Apache-2.0 |

Copyright (c) 2026 ArtCraft Team and the craft-libs contributors. The license texts are in each
crate folder. These crates are excluded from the Zenocast workspace: their own unit tests need
upstream test tooling and are run upstream.
