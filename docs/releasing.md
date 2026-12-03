# Releasing

A release is a tag. `v0.1.0` releases the manifest's version `0.1.0`; `v0.1.0-rc.1` and
`v0.1.0-showcase.8` are pre-releases of it. A tag is annotated, and its message is the release
title. Below 1.0 a MINOR bump may break; a PATCH never does.

## Cutting a release

1. **The manifest names the version.** `[workspace.package] version` in the root `Cargo.toml`
   equals the tag without its `v`. A pre-release of that version needs no bump:
   `v0.1.0-showcase.8` is a pre-release of `0.1.0`. A new version is set with `Cargo.lock` and
   committed before anything is tagged.
2. **Look first.** `cargo xtask release-check v0.1.0` checks the name against the manifest of
   `HEAD` and prints the notes of the release: the Conventional Commits since the previous
   `v*` tag, breaking changes first, then features, fixes and performance changes, the rest
   counted, and the VisionCraft pin. A tag that does not exist yet is checked as the tag of
   `HEAD`.
3. **Tag and push**, each with the owner's go:

   ```sh
   git tag -a v0.1.0 -m "GameCraft v0.1.0"
   git push origin v0.1.0
   ```

   A release (no hyphen in the tag) must be on `main`: its commit is checked to be an ancestor
   of `origin/main`. A pre-release may be on any branch.

The push of the tag starts the `release` workflow (`.github/workflows/release.yml`).

## What the pipeline checks

| Job | What it does |
|---|---|
| `verify` | `cargo xtask release-check` on the tagged commit: the tag is `v` and a semantic version, it is the manifest's version or a pre-release of it, it is annotated, and a release is on `main`. It writes the notes. |
| `gate` | The `ci` workflow on the tagged commit (`check`, `gpu-tests` in six shards, `wasm-hash`, `deny`), without build caches. `gate` is done only when every job of the workflow passed, so `build` waits for all of them. |
| `build` | `gamecraft-cli` and `gamecraft` for Linux x86_64, in release mode, their AppImage, and `SHA256SUMS` over all of them. |
| `publish` | One GitHub release with every file and the notes; a pre-release when the tag has a hyphen. It runs only when the three jobs before it passed: a tag never yields half a release. |

The gate splits the tests so that no hosted job nears the six hours GitHub allows it: the
integration test binaries that draw pictures on a software Vulkan adapter are nearly all of the
time, so `cargo xtask ci --no-gpu-tests` (the `check` job) leaves them out. The `gpu-build`
job builds the listed binaries once with `cargo test --no-run`, and the six `gpu-tests` jobs
download the archive and each run a shard without compiling. They use `RUST_TEST_THREADS=2`:
two picture tests at a time, the memory of a hosted runner. Locally,
`cargo xtask gpu-tests --shard N/6` still builds its own binaries; `--dry-run` lists them and
the seconds expected of each shard.
Every integration test file of `gamecraft-render`, `gamecraft` and
`gamecraft-cli` is listed in `xtask/src/gpu_tests.rs`, as GPU (with a weight: the seconds its
tests take on a typical hosted runner, so the shards take about the same time) or as CPU-only; a
unit test of `xtask` fails for a file in neither list, so a new test file must
be added there and every test binary runs in exactly one place. `cargo xtask ci` without a flag
still runs everything. To re-measure the weights, read each binary's `finished in Ns` line from
the `gpu-tests` job logs of a release gate.

A failed check says what to do: the tag to use, or the version to set in the manifest. Every
action the workflows use is pinned to the commit its version resolves to; to move one, change
the SHA and the version in the comment together.

## A dry run

Push the tag, then start the workflow by hand (Actions, *Run workflow*) with the tag as its
input. With `dry_run` on, the default, it verifies, checks and builds, and leaves the binaries,
the AppImage, the checksums and the notes as artefacts of the run: nothing is published. To
publish what a dry run built, run it again with `dry_run` off: the same jobs run, and the last
one publishes.

## The AppImage

A release has one file that runs the window and the CLI without an install:
`gamecraft-<tag>-x86_64.AppImage`, built in the `build` job by `cargo xtask appimage`
(`docs/development.md`, *The AppImage*). It holds the two Linux x86_64 binaries, a starter
and an icon, and nothing of a system: no C library, no Vulkan loader, no graphics driver. So,
like the plain window binary, **it needs a Vulkan driver** (on Debian and Ubuntu
`mesa-vulkan-drivers`, or the driver of the GPU), and it runs where the plain binaries run.

1. Make it executable, once: `chmod +x gamecraft-v0.1.0-x86_64.AppImage`.
2. Double-click it, or run it: the window opens the engine's example world. A world file or a
   project folder is an argument: `./gamecraft-v0.1.0-x86_64.AppImage my.gamecraft`.
3. The command line is behind `cli`, the first argument; everything after it goes to
   `gamecraft-cli` unchanged:

   ```sh
   ./gamecraft-v0.1.0-x86_64.AppImage cli --help
   ./gamecraft-v0.1.0-x86_64.AppImage cli render my.gamecraft --out my.png
   ./gamecraft-v0.1.0-x86_64.AppImage cli mcp
   ```

   A shell alias is shorter: `alias gamecraft-cli='/path/to/gamecraft-v0.1.0-x86_64.AppImage cli'`.
   `cli` is reserved as the first word: a world of your own called `cli` is given as a path,
   `./cli`. `--version` and `--help` are the window's, before any `cli`.

The file is mounted through FUSE when it starts, which needs the `fusermount` program (the
package `fuse3` on Debian, Ubuntu and Fedora). Where FUSE is missing or not allowed, extract
and run instead:

```sh
./gamecraft-v0.1.0-x86_64.AppImage --appimage-extract-and-run
```

In an X11 session the window needs xkbcommon's X11 library (`libxkbcommon-x11-0` on Debian and
Ubuntu, `libxkbcommon-x11` on Fedora), which KDE and most X11 desktops install; in a Wayland
session it does not.

## Verifying a download

Every file of a release is listed in `SHA256SUMS`. Put the files next to it and run:

```sh
sha256sum -c SHA256SUMS
```

Every line must say `OK`. The window `gamecraft` and the AppImage need a Vulkan driver;
`gamecraft-cli` does not.
