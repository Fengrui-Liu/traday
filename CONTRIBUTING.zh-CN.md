# 参与贡献 Traday

[English](CONTRIBUTING.md) | 简体中文

可以从[首次贡献任务](ROADMAP.md#starter-tasks)开始，也可以先在 Issue 描述遇到的问题。较大的改动建议先讨论使用场景与预期结果。安全问题请走[私下反馈渠道](SECURITY.md)。

## 配置开发环境

桌面端需要 macOS 15 及以上版本、Xcode 命令行工具、稳定版 Rust、Node 24.16 及以上版本和 pnpm 11.20.0。在仓库根目录执行以下命令。

```sh
pnpm install --frozen-lockfile
pnpm dev
```

开发版使用独立的 `app.traday.desktop.dev` 目录。本地 Release 包与安装版共享工作区。请用开发版试验。详见[开发文档](docs/DEVELOPMENT.md)、[架构说明](docs/ARCHITECTURE.md)和[扩展指南](docs/EXTENDING.md)。

## 提交前检查

从仓库根目录运行检查。桌面端构建脚本输出本机临时签名的 `build/Release/Traday.app`。

```sh
pnpm format:check
pnpm test
pnpm build
cargo fmt --manifest-path apps/desktop/src-tauri/Cargo.toml -- --check
cargo clippy --locked --manifest-path apps/desktop/src-tauri/Cargo.toml --all-targets -- -D warnings
cargo test --locked --manifest-path apps/desktop/src-tauri/Cargo.toml
./scripts/build-app.sh
```

官网落地页（Landing Page）开发只需 Node 和 pnpm。

```sh
pnpm --filter traday-landing-page install --frozen-lockfile --ignore-scripts
pnpm test:landing
pnpm build:landing
```

- 在 PR 说明行为变化、复现方式、验证结果和未覆盖的部分。界面调整请用虚构数据截图，检查中英文、浅色、深色和窄窗口。
- 桌面文案在 `apps/desktop/src/lib/i18n/{en,zh-CN}.ts` 同步维护，占位符保持一致。原生菜单位于 `apps/desktop/src-tauri/src/menu.rs`。官网文案在 `apps/landing-page/src/i18n.js`。
- 新命令实现在 `apps/desktop/src-tauri/src/commands/`，登记到 `build.rs`，并在 `capabilities/main.json` 显式授权。构建时自动生成处理器，Rust 测试校验权限清单。
- 修改 OpenUI 后请核对 `apps/desktop/src-tauri/openui/` 生成文件并与源码一起提交。调整依赖时请同步提交锁文件并[更新许可清单](docs/RELEASE.md#review-dependencies)。
- 公开 JSON、资讯订阅和 MCP 复用 `net.rs` 的地址与网络策略。保留逐项授权，不添加交易或修改外部账户的操作。
- 不要提交真实密钥、带签名的链接、私人日记、`connection.env`、数据库或构建产物。详见[数据与隐私](docs/PRIVACY.md)。

提交贡献即表示同意将贡献内容按 [Apache-2.0](LICENSE) 授权。
