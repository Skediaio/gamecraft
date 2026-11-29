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
| `gate` | The `ci` workflow on the tagged commit (`check`, `wasm-hash`, `deny`), without build caches. |
| `build` | `gamecraft-cli` and `gamecraft` for Linux x86_64, in release mode, and `SHA256SUMS` over them. |
| `publish` | One GitHub release with every file and the notes; a pre-release when the tag has a hyphen. It runs only when the three jobs before it passed: a tag never yields half a release. |

A failed check says what to do: the tag to use, or the version to set in the manifest. Every
action the workflows use is pinned to the commit its version resolves to; to move one, change
the SHA and the version in the comment together.

## A dry run

Push the tag, then start the workflow by hand (Actions, *Run workflow*) with the tag as its
input. With `dry_run` on, the default, it verifies, checks and builds, and leaves the binaries,
the checksums and the notes as artefacts of the run: nothing is published. To publish what a
dry run built, run it again with `dry_run` off: the same jobs run, and the last one publishes.

## Verifying a download

Every file of a release is listed in `SHA256SUMS`. Put the files next to it and run:

```sh
sha256sum -c SHA256SUMS
```

Every line must say `OK`. The window `gamecraft` needs a Vulkan driver; `gamecraft-cli` does
not.
