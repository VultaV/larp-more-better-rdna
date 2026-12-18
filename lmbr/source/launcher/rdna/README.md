# Jjamppong RDNA desktop launcher

Open the prepared **JjamppongLauncher.exe** in its original folder, wait for the RX 9070 XT check and select **Play**. Trial 276 starts with **Baseline 274**. For a different graphics profile, open **Graphics**, select a button and press **Play**. The selection lasts for one launch. Press Escape to return to Home. Tab or the D-pad moves focus. Enter or the A button selects. The app leaves a changed pinned file in place and can block the next launch.

## Console reference profiles

The comparison comes from the user-supplied image `65184_11797591075305.jpeg` as transcribed in the request. The names are unofficial visual references. All four buttons use the same Series X runtime. The [engine mapping](../../crates/larp-hle/src/settings/console_reference.rs) resolves all 30 entries together in memory and keeps the desktop settings file intact. The launch log records the request before the title's first apply. “Game” leaves that field to the title.

| Graphics option | Series S | Series X / PS5 | PS5 Pro |
| --- | --- | --- | --- |
| Global illumination | Medium | Medium | High |
| Directional / local shadows | Medium / Low | High / High | Low / Low |
| Textures and tessellation | Medium / Low | High / High | High / High |
| BVH | Low | High | Ultra |
| RT directional and local shadows | Low¹ | Low¹ | High² |
| RT distant light shadows | Off | Off | On |
| Alpha shadows / tinted alpha | Low / Off | Medium / On | High / On |
| Grass shadows, trees and impostors | Low | Medium | Medium |
| Texture streaming and timecycle | Low | Medium | Medium |
| Decoration resolution shift | 1 | 0 | 0 |
| Grass LOD / manual mip bias | 0.8 / −1.5 | Game / Game | Game / Game |
| Hair GPU budget and simulation | Low | High | High |
| Motion blur scale / limit | Game / 16 | Game / 16 | 1.5 / 16 |
| Max vehicle texture / HD count | Medium / 0 | Ultra / 2 | Ultra / 2 |
| Max weapon texture and volumetric lighting | Low | Medium | Medium |
| Water simulation and waves | Medium | High | High |
| Water tessellation | Low | Game | Game |

¹ The chart specifies Off. This engine labels zero as Low. The mapping uses Low for these two quality fields. Hardware RT and dynamic shadows remain enabled. Only the distant-light switch has an explicit Off.

² The engine retains its RT and tree safeguards, so the title can constrain requested values. Check the first-apply log.

No verified direct mapping was available for standalone hair quality, terrain and terrain shadows, particle lighting, AI, population or traffic density, or physics. The launcher leaves those fields alone. The console choices do not adjust render scale, output, upscaling, sharpness, NR, RR, frame generation or the frame cap.

## Source and scope

Based on [Larp More Better v0.7.0-experimental](https://github.com/larp-more-better/larp-more-better/tree/862f596cfdfa64e048322106a8caba3ae2083d05/launcher) at commit `862f596cfdfa64e048322106a8caba3ae2083d05`, launcher tree `40fd5f0ac76c2b13ff2fd2a1a458b3eb1b0280b5`. Retain the [GPL-3.0-or-later license](../../LICENSE), [upstream credits](../../CREDITS.md), [Inter font license](../assets/fonts/Inter-LICENSE.txt) and original component notices.

* The separate Cargo workspace uses LMB's [UI](../crates/larp-ui), [D3D12 surface](../crates/larp-ui-d3d12), dusk background, [native window and input loop](../apps/larp-launcher/src/window.rs) and [Windows resources](../apps/larp-launcher/build.rs). The RDNA target selects its own controller and Play action. The stock package retains its own startup path.
* The [controller](src/gui.rs) exposes Home, Graphics and Profile. The [profile check](src/profile.rs) verifies the local manifest, engine, runtime inventory, settings and eligible adapter before enabling Play. It rejects linked or unexpected runtime files. The original title is opened for a read-only fingerprint. No game data, runtime binaries or local paths are included in this source directory.
* The [handoff](src/launch.rs) releases the launcher surface before starting the child, checks for another player, sets the working directory to the private `bin`, starts the pinned engine directly and waits for exit. It builds a clean environment from allowed Windows variables and explicit options. The updater, remote reports, package installer, NVIDIA driver setup and stock game selection are outside this target.
* Desktop has separate saves, settings, cache, temporary directories and per-session logs under `desktop`. QA uses `qa-xe` or `qa-fsr`. Only the QA folders enable diagnostic capture, the local test pad and graceful stop. Desktop and the XeFG verification use the same `bin` runtime. Preserve provider logs before desktop use. FSR FG verification has a separate `bin-fsr` directory. Both use the same engine hash.

## Reproduce the local checks

Use the existing x64 MSVC toolchain, Windows SDK resource compiler and Rust 1.98.1 from this directory. The helper compares every registry lock entry against the upstream launcher or engine lock, checks the Windows crate archives and verifies the nine UI shader and root signature files. Only local inputs are used.

```powershell
.\verify-inputs.ps1
cargo +1.98.1 test --release --locked --offline
cargo +1.98.1 clippy --release --locked --offline --no-deps --all-targets -- -D warnings
```

For a prepared local QA profile, set `JJAM_PROFILE_SHA256` to the result of `node goal-road/rdna/desktop275.mjs identity` from the separate Jjamppong QA checkout before running `cargo +1.98.1 build --release --locked --offline`. The build embeds only a digest. A build without that digest cannot start the game. Keep the local manifest, save data and private module inventory outside version control. Moving the executable without its bound profile is unsupported.

## What was exercised

The `--check` preflight requires both fresh verification profiles. The one-time `--ui-smoke` action renders six screenshots without starting the engine. The single-use `--qa-play` (XeFG) and `--qa-fsr` (FSR FG) checks use the published Play button and require the Series X / PS5 reference. F10 FG stays off for both. The user-facing profile retains external XeFG 2× and one Mochi pass ahead of FSR Quality. FSR FG remains a QA choice.

In trial 275 on 18 December 2026 the hardware D3D12 path rendered all three pages on RX 9070 XT. The launcher started the 274 engine (`e48980b`) and reached PLAYER and a stationary outdoor scene. It returned 0 after a normal game exit. The 274 and 275 first-apply maps matched, including the title's tree tessellation override. See [RDNA history](../../RDNA.md). No manual desktop playthrough, sustained display-rate result or building flicker fix is claimed.
