# Gearlever releases and updates

Gearlever is the supported way to install and update Rigel and Bellatrix. Do
not replace files under `~/.local/appimages/` by hand. Gearlever tracks the
AppImage path, versioned filename, zsync update information, and desktop entry
together; manual replacement makes those records disagree.

## How Gearlever finds an update

Gearlever does not use the release tag embedded in the AppImage. Its GitHub
updater requests:

```text
https://api.github.com/repos/jonathonp3/sirius-os-audio/releases/latest
```

It then matches the provider filename pattern for the app, for example:

```text
Rigel-*.AppImage.zsync
Bellatrix-*.AppImage.zsync
```

GitHub's `/releases/latest` endpoint returns exactly one release: the newest
published, non-prerelease release. Both apps publish to the rolling `latest`
release. It must contain the current assets for **both** apps. If the newest
release contains only Rigel or only Bellatrix, Gearlever reports:

```text
found 0 possible file targets
```

for the missing app. Do not create another published release that becomes the
newest one and lacks either app's assets; keep `latest` published and
non-prerelease.

## Release contract

The release is:

```text
https://github.com/jonathonp3/sirius-os-audio/releases/tag/latest
```

It must contain the current:

```text
Rigel-<version>.AppImage
Rigel-<version>.AppImage.zsync
Rigel-<version>.AppImage.sha256
Bellatrix-<version>.AppImage
Bellatrix-<version>.AppImage.zsync
Bellatrix-<version>.AppImage.sha256
```

Each AppImage embeds zsync information pointing at that same `latest` release
(`apps/rigel/packaging/package-appimage.sh` and
`apps/bellatrix/packaging/package-appimage.sh`). Each app's workflow publishes
its AppImage, `.zsync` and checksum, then prunes that app's previous assets.

## Publishing a new build

Publishing is automated. Pushing to `main` runs the relevant app workflow:

```text
.github/workflows/rigel-appimage.yml
.github/workflows/bellatrix-appimage.yml
```

The workflow builds from committed source, publishes to `latest`, and prunes
the previous version's assets. Do not build or upload locally.

Before pushing, bump the version in:

```text
apps/rigel/Cargo.toml
apps/bellatrix/Cargo.toml
Cargo.lock
apps/rigel/packaging/org.siriusos.Rigel.metainfo.xml
apps/bellatrix/packaging/org.siriusos.Bellatrix.metainfo.xml
```

If a change is in the shared engine and ships in both apps, bump and publish
both. Never rebuild a release and reuse the old version; Gearlever uses the
version and zsync hash to decide whether an update exists.

Verify that GitHub returns the expected release and assets:

```bash
gh api repos/jonathonp3/sirius-os-audio/releases/latest \
  --jq '.tag_name, (.assets[].name)'
```

It must print `latest` and include the current Rigel and Bellatrix AppImage and
`.AppImage.zsync` names. Then update each app with:

```text
Gearlever → Rigel → Update
Gearlever → Bellatrix → Update
```

After updating, verify the installed version from Gearlever or by running the
managed AppImage with `--version`. Do not fix a failed update by copying a file
into `~/.local/appimages/`.

Manual publishing is only for a broken workflow. First re-run the workflow from
GitHub Actions. If that cannot work, publish only artifacts built from the
committed GitHub source, including both apps' `.AppImage`, `.AppImage.zsync`
and `.AppImage.sha256`, to the existing `latest` release. Replace previous
assets; do not leave old versions visible.

## Local-build rule

Local artifacts are for testing only. They are not the release source of truth.
If a local build fixes a problem, commit the source, rebuild through the
workflow, publish to GitHub, and let Gearlever install that published artifact.
This keeps the installed AppImage, its versioned Gearlever copy, and its update
metadata consistent.

Never copy a local build into `~/.local/appimages/`. That path is tracked by
Gearlever, and replacing the file behind its back desynchronises the recorded
version, the embedded zsync information, and the desktop entry. There is no
repair short of removing and re-adding the app.

## Troubleshooting Gearlever

Check which release GitHub considers latest:

```bash
gh api repos/jonathonp3/sirius-os-audio/releases/latest \
  --jq '.tag_name, (.assets[].name)'
```

It must print `latest` and include both apps' AppImage and `.zsync` names.

Check the Gearlever log:

```bash
tail -100 ${XDG_STATE_HOME:-$HOME/.local/state}/gearlever/gearlever.log
```

`found 0 possible file targets` means the latest release does not contain a
filename matching the app's update pattern. Check that both workflows published
their `.AppImage.zsync` to `latest` and did not prune it.

## Related

- [README](../README.md)
- [Packaging rules](PACKAGING.md)
- [Rigel workflow](../.github/workflows/rigel-appimage.yml)
- [Bellatrix workflow](../.github/workflows/bellatrix-appimage.yml)
- [Rigel packaging](../apps/rigel/packaging/package-appimage.sh)
- [Bellatrix packaging](../apps/bellatrix/packaging/package-appimage.sh)
- [Rigel metadata](../apps/rigel/packaging/org.siriusos.Rigel.metainfo.xml)
- [Bellatrix metadata](../apps/bellatrix/packaging/org.siriusos.Bellatrix.metainfo.xml)
