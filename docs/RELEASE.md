# macOS releases

## Install a release

The universal DMG supports Apple Silicon and Intel Macs running macOS 15 or later. The app uses an ad hoc signature. It has no Developer ID signature or Apple notarization, so macOS may block the first launch.

Download the DMG and `SHA256SUMS` from the same [GitHub release](https://github.com/Fengrui-Liu/traday/releases). Run this command in their download directory.

```sh
shasum -a 256 -c SHA256SUMS
```

The checksum verifies that the DMG matches the published file. It cannot identify the publisher. Continue only if you trust the source and the DMG reports `OK`.

Open the DMG and drag `Traday.app` onto the Applications folder in the same window. Once copying finishes, eject the disk image and launch Traday from Applications.

If macOS cannot verify the developer, see [Apple’s guidance on opening downloaded apps](https://support.apple.com/en-us/102445). Stop if macOS reports damage or malware.

## Build locally

After [installing dependencies](DEVELOPMENT.md), use `./scripts/build-app.sh` for your CPU. To build and package a universal release, run these commands from the root with the current version tag.

```sh
rustup target add aarch64-apple-darwin x86_64-apple-darwin
./scripts/build-app.sh --universal
./scripts/package-release.sh v0.1.0
```

The build script replaces `build/Release/Traday.app` and signs it locally. The packaging script mounts the compressed DMG read-only. It checks the Applications shortcut, app version, both architectures and signature, then ejects the image. The output files are `build/Release/Traday-v0.1.0-macos-universal.dmg` and `build/Release/SHA256SUMS` for this example. Neither step needs an Apple developer account.

## Review dependencies

1. Run `pnpm notices` after installation and the two-target Cargo fetch in [development](DEVELOPMENT.md). Review the inventory diff and keep `apps/desktop/ATTRIBUTIONS.txt` current for source adaptations and embedded software.
2. The generator traverses installed npm production dependencies and Rust normal dependencies for both macOS targets. It collects package license declarations and available top-level license, notice and copyright files. Packages without top-level text require a versioned attribution line such as `npm name@1.0.0` and the corresponding notice in `apps/desktop/ATTRIBUTIONS.txt`. Review vendored code, fonts, images and changes in license terms manually. The generated inventory is a review aid.
3. Verify `Traday → Open Source Licenses…` opens the packaged notices. The runtime picker uses Lucide symbols and provider names. Record provenance and usage permission before adding third-party logos. Keep personal data out of screenshots.
4. Review ignored files and staged changes for credentials, user data and build outputs. Check the public repository and download links from a signed-out browser before announcing them.

## Publish a version

The workflow uses GitHub’s built-in token. No Apple certificates or API keys are required. To control who can publish, restrict tag creation to maintainers and configure reviewers for the `release` environment.

Update `apps/desktop/package.json`, `apps/desktop/src-tauri/tauri.conf.json`, `apps/desktop/src-tauri/Cargo.toml`, the Cargo lockfile and [the changelog](../CHANGELOG.md). Run `node scripts/check-version.mjs v0.1.0` with the intended tag, complete CI and smoke-test a clean install and a prior workspace using disposable data.

The tag applies only to the desktop app. The landing page keeps its own package version and [deploys from main](../.github/workflows/deploy-landing.yml) to Cloud Run (`https://traday.cloud.run/`) when the site, shared brand assets, workspace configuration or deployment workflow changes.

Pushing a `vMAJOR.MINOR.PATCH` tag triggers [the release workflow](../.github/workflows/release.yml). The macOS job runs tests and packages the app using the same commands as a local build. Only the publish job has write access. It verifies the checksum and attaches the DMG and `SHA256SUMS` to a GitHub release for the existing tag. Inspect both files before announcing the release.
