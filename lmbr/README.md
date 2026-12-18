# Larp More Better RDNA (LMBR)

**Larp More Better RDNA (LMBR) is an AMD Radeon development fork of [Larp More Better v0.7.0-experimental](https://github.com/larp-more-better/larp-more-better/commit/862f596cfdfa64e048322106a8caba3ae2083d05) (`862f596`).** This branch tracks changes tested on Windows with a Radeon RX 9070 XT. It keeps the upstream renderer, CPU translation, shader compiler, memory manager and I/O as its starting point.

The project grew out of Jjamppong. The existing executable names, configuration keys and save paths stay compatible with those local builds.

## What changed

* The startup path handles Radeon-only systems while retaining the upstream path for mixed adapters. Optional ray tracing ownership checks and wide shader attributes have separate switches.
* The native [desktop launcher](source/launcher/rdna/README.md) keeps the tested AMD profile separate from upstream defaults. Its local profile requires an independently prepared environment.
* **Baseline 274** remains selected at startup. **Console reference** offers Series S, Series X / PS5 and PS5 Pro as approximate graphics profiles. These options leave resolution, upscaling, neural rendering and frame generation alone.
* Camera and timing diagnostics are opt-in. The project reports base render cadence and presentation calls separately. A configured interpolation multiplier alone cannot establish the displayed frame rate.

## Source layout

The `rdna` branch contains a source overlay. The [new files](source/) and [changes to existing files](changes.patch) are separate so that published commits contain only the RDNA work and its notices. [Development notes](source/RDNA.md) describe the changes and their limitations. Relative links inside the overlay resolve in the reconstructed tree. Each [source manifest](upstream.json) identifies the upstream commit, the corresponding local revision, its full Git tree and the SHA-256 of every changed file. Local revision IDs identify the test build and can differ from this branch’s commit IDs.

This is a source project. Game data, account material, runtime packages, native binaries, replacement shaders, personal profiles, saves, raw traces and screenshots are excluded. Keep your working installation, caches and settings separate.

## Verify a checkout

Use Node.js 22 or newer, Git and an existing local copy of the pinned LMB source. Run these commands from this repository. Replace `../lmb` with the path to that copy.

```sh
node --test tools/verify.test.mjs
node tools/verify.mjs ../lmb
```

The verifier reads the base commit, applies the changes in a temporary Git index, checks every changed file and compares the full reconstructed source tree with the recorded tree. It needs no network access and leaves the upstream checkout unchanged.

To inspect a single combined patch, supply a new file name. The second command checks the patch in a separate clean checkout of the exact base commit.

```sh
node tools/verify.mjs ../lmb --patch ../rdna-source.patch
git -C ../lmb apply --check ../rdna-source.patch
```

## Credits and license

The source changes follow [GPL-3.0-or-later](LICENSE). Thanks to the LMB maintainers and contributors, [CuddlyBlanket’s larp-frontier](https://git.gtahub.st/cuddlyblanket/larp-frontier) and the upstream authors. See [credits](CREDITS.md) and [RDNA notices](NOTICE.md) for provenance, retained component notices and the scope of the changes. This is an independent development branch. It makes no claim of endorsement by the upstream authors or hardware vendors.
