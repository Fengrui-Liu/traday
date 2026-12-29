## Summary

<!-- Describe what this PR changes and why. -->

## Type of Change

- [ ] Bug fix
- [ ] New feature
- [ ] Refactor / cleanup
- [ ] Documentation / localization

## Verification

- [ ] `pnpm format:check && pnpm test && pnpm build`
- [ ] `cargo test --locked --manifest-path apps/desktop/src-tauri/Cargo.toml`
- [ ] If UI changed: verified both `zh-CN` and `en` locales and light/dark appearance
- [ ] No secrets, personal `.env.local`, `connection.env`, or `.sqlite` database files included
- [ ] Reviewed any generated OpenUI changes (`apps/desktop/src-tauri/openui/`) and updated third-party notices for dependency changes
- [ ] Used fictional data in screenshots and described any untested paths
