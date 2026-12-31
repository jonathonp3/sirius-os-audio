# Packaging and release rules

These rules are the same contract as `sirius-os-harness`: source, bump, push,
CI builds, publish to one `latest` release, users update with Gearlever. COPR
RPMs are built from app-specific tags. There is no Flatpak build and no local
AppImage step.

## The only supported path

```text
edit source -> bump app version -> push to main via PR -> CI builds
-> publish to `latest` -> user updates with Gearlever
```

Each app has its own workflow and its own artifact. Both publish to the single
consolidated release, `releases/tag/latest`.

## Rules

1. **Do not build AppImages locally.** Packaging scripts are CI-only. Local
   `cargo build` and `cargo test` are fine.

2. **Do not copy anything into `~/.local/appimages/`.** Gearlever tracks the
   file, recorded version, embedded zsync information and generated desktop
   entry together. Replacing the file behind its back desynchronises all four;
   there is no repair short of removing and re-adding the app.

3. **Do not force an update on a running AppImage.** It fails with
   `Text file busy`; closing the app to work around it can lose state. Ask the
   user to quit it.

4. **Do not hand-edit the `latest` release.** Workflows publish and prune it.

5. **Do not bump a version without pushing it.** A bump that never reaches
   `main` makes the shipped artifact disagree with the source.

6. **Never reuse a version.** Gearlever compares the version in the filename
   against the installed one; identical versions read as up to date.

7. **Verify from the published artifact, not the build log.** Download the
   AppImage, extract it, and confirm the change is inside.

8. **No Flatpak.** Distribution is COPR RPM and AppImage.

## Artifact names

| App | Binary | AppImage | Metadata |
| --- | --- | --- | --- |
| Rigel | `rigel` | `Rigel-<version>.AppImage` | `Rigel-<version>.AppImage.zsync`, `.sha256` |
| Bellatrix | `bellatrix` | `Bellatrix-<version>.AppImage` | `Bellatrix-<version>.AppImage.zsync`, `.sha256` |

App IDs: `org.siriusos.Rigel`, `org.siriusos.Bellatrix`.

The engine binary `sirius-audio` is bundled inside each AppImage (for example
`usr/lib/sirius-audio/sirius-audio`). It is not a separate AppImage and is not
installed system-wide.

## COPR RPMs

The COPR packages are:

- `sirius-os-rigel` (`rigel-v<version>`)
- `sirius-os-bellatrix` (`bellatrix-v<version>`)

Each RPM bundles its own copy of the shared `sirius-audio` daemon under
`/usr/libexec/sirius-audio-<app>/` and installs a launcher at
`/usr/bin/<app>`. That matches the AppImage, where each app carries the engine
beside its own binary.

The workflows are:

- `.github/workflows/rigel-copr.yml`
- `.github/workflows/bellatrix-copr.yml`

Both check out the sibling `sirius-os-media` repository, build an SRPM with
vendored Cargo dependencies, submit it to COPR, and attach it to the
version-tagged GitHub release.

## Workflows

- `.github/workflows/rigel-appimage.yml`
- `.github/workflows/bellatrix-appimage.yml`

Both:

- trigger on `main` changes to their app, `crates/**`, `Cargo.toml`,
  `Cargo.lock`, and their own workflow;
- build with `cargo build --release --locked`;
- produce the AppImage and `.zsync` with the packaging script;
- generate a `.sha256` for the AppImage;
- publish to `latest` with `softprops/action-gh-release`;
- prune older assets for that app from `latest`;
- fail the job if the artifact is missing or the version is unchanged.

Packaging scripts:

```text
apps/rigel/packaging/package-appimage.sh
apps/bellatrix/packaging/package-appimage.sh
```

They use `appimagetool` (continuous) and require the app binary, desktop file,
icon and metainfo file. They must not call `git`, modify source, or write
outside the build directory.

## Version sources

| App | Bump this | Metainfo |
| --- | --- | --- |
| Rigel | `apps/rigel/Cargo.toml` | `apps/rigel/packaging/org.siriusos.Rigel.metainfo.xml` |
| Bellatrix | `apps/bellatrix/Cargo.toml` | `apps/bellatrix/packaging/org.siriusos.Bellatrix.metainfo.xml` |

If a change is in the shared engine and ships in both apps, bump **both** app
versions and publish both artifacts. A fix that only reaches one app is not
finished.

After bumping a `Cargo.toml`:

```bash
cargo generate-lockfile
git add Cargo.lock
```

CI builds with `--locked`; a stale lockfile fails the same way.

## Release checklist

1. Tests and app builds pass locally.
2. App version(s) bumped; metainfo `<release>` entry added; lockfile current.
3. PR merged to `main`.
4. Both relevant workflows finish green.
5. `latest` contains the new `.AppImage`, `.zsync` and `.sha256`; older assets
   for that app are pruned.
6. Download the published AppImage and verify:

   ```bash
   ./Rigel-<version>.AppImage --appimage-extract
   ./squashfs-root/usr/bin/rigel --version
   test -x squashfs-root/usr/lib/sirius-audio/sirius-audio
   ```

7. Only then tell the user to update. Gearlever handles the download and
   desktop entry.

## What not to publish

- Debug builds, test fixtures, `target/`, source tarballs, or an engine-only
  AppImage.
- Assets for a version that failed validation.
- A build from a branch other than `main`.
- Artifacts without `.zsync`; update delivery depends on it.

## Failure handling

- Build fails: read the log, fix the cause, push again. Do not route around CI.
- Version check fails: bump the version; do not reuse it.
- Artifact is missing: fix the packaging script; do not upload by hand unless
  the user explicitly asks.
- Published artifact is wrong: fix forward with a new version. Do not overwrite
  the existing asset.
