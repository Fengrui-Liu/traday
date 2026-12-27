# Roadmap

These are proposed priorities. See [the changelog](CHANGELOG.md) for implemented changes.

## Next

- Test the universal DMG downloaded from GitHub on Apple Silicon and Intel, including first launch with new and existing workspaces.
- Expand filing coverage with issuer-specific fixtures. Keep unsupported accounting fields explicit.
- Complete bilingual runtime diagnostics and make data gaps easier to distinguish from offline access.

## Starter tasks

Choose one small change. Check [open issues](https://github.com/Fengrui-Liu/traday/issues) for related work and include a test or a screenshot in the pull request.

| Task | Where to start | Done when |
| --- | --- | --- |
| Test a company that reports revenue without gross profit | `apps/desktop/src-tauri/tests/fixtures/` and `src/sec.rs` | A local test demonstrates that no margin is invented. |
| Localize one CLI detection failure | `apps/desktop/src-tauri/src/model.rs` and `apps/desktop/src/lib/i18n/` | A missing client produces a helpful message in both languages without exposing credentials. |
| Exercise a narrow journal window | `apps/desktop/tests/native.tsx` and `apps/desktop/src/features/journal/` | A 580-pixel window can open the first-entry form and navigate between saved entries without overlapping controls. |

See [contribution guidelines](CONTRIBUTING.md) and [development commands](docs/DEVELOPMENT.md).
