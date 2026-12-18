# Jjamppong RDNA desktop launcher

Trial 275 uses a fixed RX 9070 XT profile. Open the prepared **JjamppongLauncher.exe** in its original folder, wait for **Ready**, then select **Play**. The Graphics and Profile pages show the requested settings. Use the engine's first apply and provider logs to check what ran. Changing a pinned file can block the next launch. The app leaves changed files in place.

## Source and scope

Based on [Larp More Better v0.7.0-experimental](https://github.com/larp-more-better/larp-more-better/tree/862f596cfdfa64e048322106a8caba3ae2083d05/launcher) at commit `862f596cfdfa64e048322106a8caba3ae2083d05`, launcher tree `40fd5f0ac76c2b13ff2fd2a1a458b3eb1b0280b5`. Retain the [GPL-3.0-or-later license](../../LICENSE), [upstream credits](../../CREDITS.md), [Inter font license](../assets/fonts/Inter-LICENSE.txt) and original component notices.

* The separate Cargo workspace uses LMB's [UI](../crates/larp-ui), [D3D12 surface](../crates/larp-ui-d3d12), dusk background, [native window and input loop](../apps/larp-launcher/src/window.rs) and [Windows resources](../apps/larp-launcher/build.rs). The RDNA target selects its own controller and Play action. The stock package retains its own startup path.
* The [controller](src/gui.rs) exposes Home, Graphics and Profile. The [profile check](src/profile.rs) verifies the local manifest, engine, runtime inventory, settings and eligible adapter before enabling Play. It rejects linked or unexpected runtime files. The original title is opened for a read-only fingerprint. No game data, runtime binaries or local paths are included in this source directory.
* The [handoff](src/launch.rs) releases the launcher surface before starting the child, checks for another player, sets the working directory to the private `bin`, starts the pinned engine directly and waits for exit. It builds a clean environment from allowed Windows variables and explicit options. The updater, remote reports, package installer, NVIDIA driver setup and stock game selection are outside this target.
* Both modes reuse the private engine and provider folder. Desktop has its own data, saves, cache, temporary directories and per-session launcher logs under `desktop`. It has no test input, trace, capture or stop request. Provider logs in `bin` can change on the next run. Preserve the sealed QA copy separately. The desktop mode also accepts the precise provider INI normalization recorded on 274. An arbitrary edited INI is rejected.

## Reproduce the local checks

Use the existing x64 MSVC toolchain, Windows SDK resource compiler and Rust 1.98.1 from this directory. The helper compares every registry lock entry against the upstream launcher or engine lock, checks the Windows crate archives and verifies the nine UI shader and root signature files. Only local inputs are used.

```powershell
.\verify-inputs.ps1
cargo +1.98.1 test --release --locked --offline
cargo +1.98.1 clippy --release --locked --offline --no-deps --all-targets -- -D warnings
```

For a prepared local QA profile, set `JJAM_PROFILE_SHA256` to the result of `node goal-road/rdna/desktop275.mjs identity` from the separate Jjamppong QA checkout before running `cargo +1.98.1 build --release --locked --offline`. The build embeds only a digest. A build without that digest cannot start the game. Keep the local manifest, save data and private module inventory outside version control. Moving the executable without its bound profile is unsupported.

## What was exercised

The `--check` preflight requires a fresh verification profile. The `--ui-smoke` mode renders three launcher screenshots locally without starting the engine. The single-use `--qa-play` mode waits for a published Play button, uses the same Play action as the user controls and enables the separate QA paths. Reusing a completed verification run is blocked.

On 18 December 2026 the hardware D3D12 path rendered all three pages on RX 9070 XT. The launcher started the 274 engine (`e48980b`) and reached PLAYER and a stationary outdoor scene. It returned 0 after a normal game exit. The 274 and 275 first-apply maps matched, including the title's tree tessellation override. See [RDNA history](../../RDNA.md). No manual desktop playthrough, sustained display-rate result or building flicker fix is claimed.
