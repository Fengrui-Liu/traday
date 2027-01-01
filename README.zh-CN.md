<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/brand/brand-mark-dark.svg" />
    <img src="assets/brand/brand-mark.png" alt="Traday" width="84" />
  </picture>
</p>

<h1 align="center">Traday</h1>

<p align="center">
  <strong>写下今天的判断，回头看它为何改变。为 macOS 打造的投资研究日记。</strong>
</p>

<p align="center">
  <a href="./README.md">English</a> | 简体中文
</p>

<p align="center">
  <a href="./LICENSE"><img src="https://img.shields.io/badge/license-Apache--2.0-2d6a4f.svg" alt="Apache-2.0 License" /></a>
  <img src="https://img.shields.io/badge/platform-macOS-black.svg" alt="macOS" />
  <img src="https://img.shields.io/badge/stack-Tauri%202%20%2B%20React%2019%20%2B%20Rust-555.svg" alt="Tauri 2 + React 19 + Rust" />
</p>

**Traday** 把研究看板、投资日记、资讯和研究方法放在同一个 Mac 工作区里。接入本机 CLI 或兼容模型后，可在对话中沉淀与推演判断、经确认再入库，并随时在本地查阅、编辑、复核与追溯版本历史。

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/screenshots/journal-zh-CN-dark.png" />
  <img src="assets/screenshots/journal-zh-CN.png" alt="日记按日期和股票对照四家公司的判断" />
</picture>

## 在 macOS 15 及以上版本体验

如果 [Releases](https://github.com/Fengrui-Liu/traday/releases) 中有通用版 DMG，请先[核对校验值](docs/RELEASE.md#install-a-release)，再打开 DMG，将 `Traday.app` 拖到“应用程序”文件夹。推出磁盘映像后，从“应用程序”启动 Traday。应用未使用 Developer ID 签名，也未经过 Apple 公证，[macOS 可能会阻止首次打开](https://support.apple.com/zh-cn/102445)。你也可以直接从源码启动。

开发环境需要 Xcode 命令行工具、稳定版 Rust、Node.js 24.16 及以上版本和 pnpm 11.20.0。开发版使用独立工作区。

```sh
git clone https://github.com/Fengrui-Liu/traday.git
cd traday
pnpm install --frozen-lockfile
pnpm dev
```

1. 打开 **基础设置**（`⌘,`）接入 Codex CLI、Claude Code、Antigravity CLI 或兼容/本地 HTTP 模型（如 Ollama、LM Studio）。
2. 按 **⌘2** 打开投资日记或按 **⌘J** 聚焦研究助手，在对话中说明标的与判断，核对或微调起草字段后点击确认保存。
3. 点开任意记录即可本地编辑、记录复核结论；有了多条记录后，按 ↑↓ 对照同一只股票的不同日期，按 ←→ 切换同一天的不同公司。

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/screenshots/detail-zh-CN-dark.png" />
  <img src="assets/screenshots/detail-zh-CN.png" alt="虚构的个股复盘示例，包含历史判断、失效条件和三档目标价" />
</picture>

## 从研究到复盘

- **看板** 用 OpenUI 呈现图表和数据。你可以手动编辑，也可以先预览助手建议，再决定是否保存。
- **日记** 按标的和日期记录三档目标价、判断依据与复核结论，保留历次修改。
- **资讯** 汇集 Yahoo Finance RSS、可选的 Finnhub 和自定义订阅，支持引用新闻向助手提问。
- **研究方法** 保存投资画像、规则和经验的历史版本，可选择允许助手查阅的方法。

研究助手支持 Codex CLI、Claude Code、Antigravity CLI、OpenAI 兼容接口，以及 Ollama、LM Studio 等本地服务。使用行情和财报前请查看[数据来源与限制](docs/DATA_SOURCES.md)。

## 数据存在哪里

兼容模型接口使用 `TRADAY_BASE_URL`、`TRADAY_MODEL` 和可选的 `TRADAY_API_KEY`。需要鉴权的 MCP 服务按地址和令牌成对配置。可以设置进程环境变量，也可以从设置页打开明文文件 `connection.env`。详见[配置模板](.env.example)。

使用 SEC 财报时，可在 `TRADAY_SEC_USER_AGENT` 中填写联系邮箱。该邮箱会随请求发给 SEC。详见[访问限制与缓存说明](docs/DATA_SOURCES.md#sec-access-and-cached-filings)。

工作区和数据缓存保存在本机 SQLite 文件中。使用 AI 时，所选服务可以收到对话上下文、日记记录和资讯。本机运行的命令行客户端也可能访问云端模型。连接模型或 MCP 服务前，请阅读[数据流与凭据说明](docs/PRIVACY.md)。

Traday 用于个人研究与记录，支持通过本机 CLI 的只读券商 MCP / Connector 同步持仓快照，不保存券商登录凭据，也不提供任何下单、改单或撤单功能。截图中的记录为虚构内容，与模型输出一样，均不构成投资建议。

## 常用快捷键

| 快捷键 | 功能 |
| --- | --- |
| `⌘K` | 全局搜索（页面、看板、组件、投资日记、资讯、研究方法） |
| `⌘1` / `⌘2` / `⌘3` / `⌘4` | 切换看板 / 投资日记 / 资讯流 / 研究方法 |
| `⌘J` | 打开投资日记并聚焦助手起草记录 |
| `⌘N` / `⇧⌘N` | 聚焦研究助手 / 新建对话 |
| `⌥⌘S` / `⌥⌘I` | 展开或收起左侧导航栏 / 右侧研究助手 |
| `⌥⌘N` | 新建看板 |
| `⇧⌘L` / `⌘S` / `⌘Z` | 编辑看板 / 保存看板 / 撤销更改 |
| `⌘R` | 刷新资讯流（资讯流页面生效） |
| `↑ ↓ ← →` | 投资日记个股详情页四向十字导航 |
| `⌘,` | 打开基础设置 |

## 参与贡献

从[贡献指南](CONTRIBUTING.zh-CN.md)、[开发与测试](docs/DEVELOPMENT.md)、[架构图](docs/ARCHITECTURE.md)或[适合首次贡献的任务](ROADMAP.md#starter-tasks)开始。另见[扩展数据源与模型](docs/EXTENDING.md)、[更新记录](CHANGELOG.md)和[安全问题反馈](SECURITY.md)。

[Apache-2.0 许可](LICENSE) · [第三方许可](apps/desktop/src-tauri/THIRD_PARTY_NOTICES.txt) · [官网预览](https://traday.cloud.run/)（[源码](apps/landing-page/README.md)）
