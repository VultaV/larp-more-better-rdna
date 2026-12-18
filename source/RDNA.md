# Jjamppong RDNA on LMB 0.7

This Windows development branch starts at the [LMB v0.7.0-experimental source snapshot](https://github.com/larp-more-better/larp-more-better/commit/862f596cfdfa64e048322106a8caba3ae2083d05) under [GPL-3.0-or-later](LICENSE). Keep [upstream credits](CREDITS.md), licenses and notices with the corresponding source. The annotated tag object is `19410a4d002198202c798b68e6921dd17ae68605` and the tree is `693b2f17ba27d39ee86eeb916d29d540b3c4ea3e`. The upstream subject identifies engine e6c0b95 and launcher 77da05a. The original README still links to the older 0.6.3 bundle. No bundled launcher or binary from that page is required for this source checkout.

## Trial 270 · Startup and renderer compatibility

The complete source tree remains the base, including the renderer, CPU translation, shader compiler, storage, memory handling, audio, input, HUD and launcher sources. The engine is built from the root Cargo workspace. Trial 270 covered the engine only. See [trial 275](launcher/rdna/README.md) for the desktop launcher. The Rust 1.98.1 offline build selects upstream's Rust Opus path on this machine without clang-cl.

* Automatic NVIDIA shader-heap queries are skipped when DXGI enumerates only AMD hardware on native Windows. A failed query, Wine or a mixed set keeps the original path. The explicit NVIDIA profile command is unchanged. The selected adapter and driver remain under the engine's control.
* `JJAM_RDNA_RT_OWNER=1` selects Jjamppong's Radeon explicit TLAS read guard from 4dd6346 and counters from 315de52. See also VODKA / SousaTrashBin 747eec1 in the source notice. In the new snapshot the translator can still encounter another recording's provisional TLAS. An earlier submitted generation is usable only with matching resource and range identity. An optional unbound view keeps its empty fallback. This guard has no global fence wait.
* `JJAM_RDNA_WIDE_VARYINGS=1` selects the graphics interface from 3c884c0 on AMD. The snapshot still couples 16-bit stage I/O to W6 on capable devices. The opt-in widens matching attributes at both ends while preserving W6 arithmetic. The host cache profile and affected shader fingerprints include the change. Use an independent cache. The 0.6.3 car and glass result does not establish a regression or a fix on 0.7.
* The Windows/adapter/driver-specific PSO identity stays intact. The upstream automatic placed-RT policy stays on its original eligible adapters. No NVIDIA library, driver profile or frame generator is forced on Radeon.

Leave both switches unset to retain upstream TLAS and shader behavior. Keep the default launch profile, save, shader cache, and executable separate. The old 261 live reflection reset and the 265, 266 and 269 experiments are excluded.

## Trial 271 · First boot on a private profile

Adapt the previously tested local QA components from the 0.6.3 development line (98cf286, 59ded47, a448105, 8634b0a and 2b319a0). The explicit player gate is limited to the existing scripted input, manual frame captures, optional per-present observations and clean primary-window close. No automated driving, material replacements or live RT setting changes are part of this trial.

The optional `JJAM_RDNA_DISPLAY` probe records the HRESULTs and raw swap-chain counters. It makes no request to generate a frame. A returned count, a render timestamp and a submitted Present call describe different stages. A successful start requires a recognized adapter, an interactive menu, a visible outdoor scene and continued rendering. It establishes no frame-rate result.

## Trial 273 · Inspect surfaces on foot

The opt-in local QA pad adapts camera and walking inputs from the earlier Jjamppong branch (c9dc126 and the first-poll fix in 4b04810, GPL-3.0-or-later). Leave `JJAM_RDNA_OBSERVE` unset for normal operation. The development profile sets it to 1 alongside the one-shot PLAYER gate, an adjacent title trace and a private script. After menu confirmation it can take a single stick cue at a time. It cannot send buttons, enter a car or operate other windows. No renderer, shader, material, driver or quality setting is changed.

An observation requires a fresh PID, ordinal, frame and a foreground world with neutral physical inputs. A forward step is limited to six seconds, other movement to 1.5 seconds and turning to 1.2 seconds. Uncertain render intervals withhold the cue or end it early and report a partial result. They never extend the step or queue a retry. Loss of focus or input contention during a cue, stalled polling and the stop file cancel the pad. Keep the actual scene check and release receipt with each observation. No benchmark data is collected by the pad.

## Trial 274 · Separate input continuity from per-present dispatch counts

On 273 B the title observation often recorded two upscales before a present and none before the next. The single-interval test cut off all 19 accepted actions. Starting a new action still requires one valid 1440p to 4K interval and a recent verified scene. For an existing hold only, check the latest three render intervals. Two through four matching dispatches are allowed in three intervals, with one through three in the last two and a substantial draw count in at least one of those two. Count zero has no dimensions. Mixed dimensions, internal FG, gaps and stalls invalidate the hold. A contiguous counter also catches a break between input polls. The release deadline, user override and focus guard are unchanged. This rule is exclusive to the optional QA controller. The trace, frame-generation path, rendering and comparison criteria stay unchanged.

## Trial 275 · Launch the same engine from the LMB desktop

The [RDNA launcher](launcher/rdna/README.md) adapts the native 0.7 UI and Play handoff for the existing 274 engine. The stock updater and NVIDIA defaults are outside the new dependency graph. The Windows build used 47 cached crate archives with matching checksums and nine verified UI resources. Eleven release tests passed. The tested release SHA-256 was `e2a9e86b536771b13fe743cd711888341e5515ced647759830c5dad6d1b175c9`.

The separate QA profile reached PLAYER and sustained outdoor rendering for 65.4 seconds on the RX 9070 XT. The observed child executable matched the direct 274 build (`81e1e848cfb5079460e10277ea73a20b7c7a27171f440498eb3eef5339aaf967`). Both used hardware RT, 2560 × 1440 to 3840 × 2160 FSR 4.1.2, one pre-upscale Mochi pass and external XeFG with one interpolation configured. The engine's FG requests stayed off. The provider repeatedly bypassed interpolation when frame inputs were unavailable. No measured presentation-rate claim follows from this startup test. The engine, water, window lighting and swap-chain implementation are unchanged.

## Trial 276 — optional console reference graphics

The [desktop profile guide](launcher/rdna/README.md) identifies the chart source, omissions and approximations. The LMB base stays at `862f596cfdfa64e048322106a8caba3ae2083d05`. Commit `f45aa8c` adds the launch-only graphics table. Commit `4002ca9` adds the opt-in QA camera and bounded test drive. The new launcher retains Baseline 274 on desktop startup. There are 13 launcher tests and 36 focused engine tests. Both test profiles use the same binary and settings file, with separate shader and pipeline seed copies. Compare confirmed provider state and effective game settings before interpreting timing.
