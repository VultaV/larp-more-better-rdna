# Source notices

This branch preserves the upstream [GPL text](LICENSE), [credits](CREDITS.md), [third-party notices](packaging/frontier-launcher/THIRD-PARTY.txt) and [Inter font license](launcher/assets/fonts/Inter-LICENSE.txt). Package and build references in those unchanged notices describe the upstream project. This branch contains no runtime redistributables or font binaries. Keep the remaining upstream notices when reconstructing the full source.

The LMB maintainers published [v0.7.0-experimental](https://github.com/larp-more-better/larp-more-better/tree/862f596cfdfa64e048322106a8caba3ae2083d05) under GPL-3.0-or-later. Its release lineage identifies engine `e6c0b95` and desktop launcher `77da05a`. The tagged Git tree is `693b2f17ba27d39ee86eeb916d29d540b3c4ea3e`.

Larp More Better RDNA (LMBR), formerly developed as Jjamppong RDNA, includes work by Jjamppong contributors who modified this source on 18 December 2026 for Windows Radeon operation. The changes include the AMD startup path, opt-in wide shader attributes and ray tracing view ownership. The latter credits [VODKA](https://github.com/skuza-oss/vodka) and SousaTrashBin’s `747eec1` as documented in the [source](source/crates/larp-gpu/src/rt/rdna_owner.rs). Earlier Jjamppong trial numbers refer to local development history. The [trial notes](source/RDNA.md) and [manifest](upstream.json) identify the changes at each checkpoint.

The Radeon launcher reuses LMB’s native desktop UI and play handoff. Keep the original launcher copyright and component notices with the reconstructed source. The development profile uses locally supplied runtimes. AMD, Intel, NVIDIA, OptiScaler and AMD-NR components retain their respective licenses. Names in the configuration and diagnostic code identify interoperability targets. No third-party runtime or model weights are supplied here.

The optional console reference settings interpret a user-supplied comparison chart. They are approximate profiles. They carry no claim of official platform settings or hardware equivalence. The chart itself is excluded.
