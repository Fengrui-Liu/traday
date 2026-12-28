# Traday Build & Contributor Guide

## Local Build & Delivery

When updating the desktop app, run `./scripts/build-app.sh` from the repository root.

- Local macOS bundle output: `build/Release/Traday.app` (built from the Tauri 2 + React + Rust project under `apps/desktop/`)
- UI screenshots and verification previews: `build/Previews`
- Always reuse the same output directories across features.

## Quick Verification Commands

```bash
# Formatting, frontend/landing tests, OpenUI validator generation, TypeScript check, and bundles
pnpm format:check && pnpm test && pnpm build

# Rust backend checks (including Tauri ACL and QuickJS OpenUI validator checks)
cargo fmt --manifest-path apps/desktop/src-tauri/Cargo.toml -- --check
cargo clippy --locked --manifest-path apps/desktop/src-tauri/Cargo.toml --all-targets -- -D warnings
cargo test --locked --manifest-path apps/desktop/src-tauri/Cargo.toml

# Full macOS release bundle
./scripts/build-app.sh
```

## Repository Conventions

- Never commit `.env.local`, `connection.env`, `*.sqlite*`, or `build/`.
- Keep all user-facing strings localized in both `apps/desktop/src/lib/i18n/zh-CN.ts` and `apps/desktop/src/lib/i18n/en.ts`, and keep `apps/desktop/src-tauri/src/menu.rs` bilingual.
- Implement new commands under `apps/desktop/src-tauri/src/commands/`. Register them in both `apps/desktop/src-tauri/build.rs` and `apps/desktop/src-tauri/capabilities/main.json` so ACL tests pass.

## Review Guidelines

- Skip generated artifacts and lockfiles marked `linguist-generated=true` in `.gitattributes` (`pnpm-lock.yaml`, `apps/desktop/src-tauri/Cargo.lock`, `apps/desktop/src-tauri/THIRD_PARTY_NOTICES.txt`, `apps/desktop/src-tauri/openui/*`, `apps/landing-page/src/glyphs.bin`); CI verifies their freshness.
- Focus reviews on host-side security boundaries (SSRF/network policy, keeping credentials in Rust and out of WebView/CLI child processes, Tauri ACL registration), SQLite migration/transaction integrity, and `zh-CN` / `en` localization parity rather than formatting already checked by CI.
