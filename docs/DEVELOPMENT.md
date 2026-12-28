# Development

Commands below start at the repository root. Desktop builds require macOS 15+, Xcode Command Line Tools and stable Rust. CI uses Node 24.16.0 and pnpm 11.20.0. The workspace is managed by a root `pnpm-workspace.yaml` with packages under `apps/desktop` and `apps/landing-page`. A landing-page-only change needs only Node and pnpm.

## Start the desktop app

```sh
pnpm install --frozen-lockfile
pnpm dev
```

Tauri regenerates the OpenUI validator and starts Vite. A standalone Vite page has no native command bridge. The debug app uses `app.traday.desktop.dev`. A locally built release uses the normal `app.traday.desktop` directory, including any existing journal. Use the debug build to experiment. See [storage and credentials](PRIVACY.md).

## Run the checks

Enable local Git hooks (auto-format + secret/conflict/size guards on commit, incremental typecheck/tests/tag validation on push):

```sh
git config core.hooksPath .githooks
```

The pre-push hook checks each app you edit. For shared changes to the root `package.json`, `pnpm-workspace.yaml`, lockfile or `assets/brand/`, it checks the apps installed locally. Brand changes also run their frontend builds to verify asset imports. Dependency manifest and lockfile edits also run `pnpm audit --audit-level=high --ignore-registry-errors` (and `cargo audit` for Cargo manifests when `cargo-audit` is installed). CI checks both apps on pull requests and pushes to `main`.

```sh
pnpm check:links
pnpm format:check
pnpm test
pnpm build
git diff --exit-code -- apps/desktop/src-tauri/openui
cargo fmt --manifest-path apps/desktop/src-tauri/Cargo.toml -- --check
cargo clippy --locked --manifest-path apps/desktop/src-tauri/Cargo.toml --all-targets -- -D warnings
cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml --locked
cargo fetch --locked --manifest-path apps/desktop/src-tauri/Cargo.toml --target aarch64-apple-darwin --target x86_64-apple-darwin
pnpm notices:check
```

If a schema or prompt changed intentionally, review and include both the source change and relevant generated diffs under `apps/desktop/src-tauri/openui/`. Regenerate notices with `pnpm notices` after changing dependencies. Check [the license review steps](RELEASE.md#review-dependencies).

Rust tests use temporary databases, temporary environment files with synthetic credentials and local HTTP fixtures. Some require loopback sockets. Live provider tests are ignored by default. Run only the named test for a service you intend to contact.

```sh
# Optional macOS window test for creating, reloading and reviewing the first entry
pnpm --filter traday-desktop test:journal

# Optional live request for one public SEC issuer
cargo test --locked --manifest-path apps/desktop/src-tauri/Cargo.toml filings_other_issuer_live -- --ignored
```

## Build the local app

```sh
./scripts/build-app.sh
```

This creates an ad hoc signed `build/Release/Traday.app` for the current CPU and verifies its signature and bundled notices. It does not install the app. See [release builds](RELEASE.md) for the universal binary. Put temporary screenshots under `build/Previews/`. Use fictional records for any examples committed to `assets/screenshots/`.

## Work on the landing page

```sh
pnpm --filter traday-landing-page install --frozen-lockfile --ignore-scripts
pnpm test:landing
pnpm build:landing
pnpm dev:landing
```

The landing page builds to `apps/landing-page/dist/` and deploys automatically to Cloud Run (`https://traday.cloud.run/`) via [deploy-landing.yml](../.github/workflows/deploy-landing.yml). See [landing page development](../apps/landing-page/README.md) for language and theme checks.
