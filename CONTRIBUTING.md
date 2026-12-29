# Contributing to Traday

English | [简体中文](CONTRIBUTING.zh-CN.md)

Choose a [starter task](ROADMAP.md#starter-tasks) or describe the problem in an issue. For large changes, discuss the user workflow and expected result first. Report security problems [privately](SECURITY.md).

## Set up a checkout

Follow [development instructions](docs/DEVELOPMENT.md) for dependencies, isolated data directories and native tests. See [architecture](docs/ARCHITECTURE.md) to find the relevant module and [extending Traday](docs/EXTENDING.md) to add a source or provider. Use macOS 15+, Xcode Command Line Tools, stable Rust, Node 24.16+ and pnpm 11.20.0 for the desktop app.

## Before opening a pull request

Run the checks from the repository root. The desktop script produces a local ad hoc signed app.

```sh
pnpm format:check
pnpm test
pnpm build
cargo fmt --manifest-path apps/desktop/src-tauri/Cargo.toml -- --check
cargo clippy --locked --manifest-path apps/desktop/src-tauri/Cargo.toml --all-targets -- -D warnings
cargo test --locked --manifest-path apps/desktop/src-tauri/Cargo.toml
./scripts/build-app.sh
```

Landing page changes only require Node and pnpm.

```sh
pnpm --filter traday-landing-page install --frozen-lockfile --ignore-scripts
pnpm test:landing
pnpm build:landing
```

- Describe the behavior change, how to reproduce it, the checks you ran and any gaps. Use fictional data in screenshots. Check both languages, light and dark appearances and a narrow window.
- Keep desktop strings in `apps/desktop/src/lib/i18n/{en,zh-CN}.ts` with matching placeholders. Keep the menu in `apps/desktop/src-tauri/src/menu.rs` bilingual. Landing page copy lives in `apps/landing-page/src/i18n.js`.
- Add Rust commands under `apps/desktop/src-tauri/src/commands/`, register them in `build.rs` and grant them explicitly in `capabilities/main.json`. The build generates the handler. Run the ACL test with the full Rust suite.
- Commit reviewed OpenUI generated files under `apps/desktop/src-tauri/openui/` with source changes. When dependencies change, [update the notices](docs/RELEASE.md#review-dependencies) and include the lockfile.
- Keep public JSON, news and MCP transport on the shared URL and network policies in `net.rs`. Preserve explicit per-tool approval. Never add trading actions or account mutations.
- Exclude real credentials, signed URLs, private journal text, `connection.env`, databases and build output. Read [data and privacy](docs/PRIVACY.md).

Contributions are licensed under [Apache-2.0](LICENSE).
