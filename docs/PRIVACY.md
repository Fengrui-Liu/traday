# Data and privacy

## Local files

The desktop app uses `~/Library/Application Support/` with a directory for each build.

| Build | Storage |
| --- | --- |
| Installed or locally built release | `app.traday.desktop/` |
| `pnpm tauri dev` | `app.traday.desktop.dev/` |
| Native test window | Temporary directory, with a separate test identifier |

`traday.sqlite` holds board revisions, journal records, methods, saved news, configuration and provider chat references. `datasets.sqlite` stores imported observations and sync state. These are ordinary SQLite files. WebView storage and external clients may hold preferences, conversations and other state. Keep the whole directory, backups, screenshots and crash reports private. These files can remain after removing the app.

## What can leave the computer

| Action | Recipient and possible data |
| --- | --- |
| Load a chart, refresh a feed or update journal quotes | Enabled services may receive tickers, issuer IDs, dates, feed URLs and ordinary request metadata. Public data starts enabled. |
| Auto-translate news stories | When set to **AI Translation**, only external news headlines and summaries (no journals, boards, or private data) are sent to the selected AI runtime. When set to **macOS Native**, translation runs completely on-device via Apple's Translation framework and never leaves the Mac. Translations are cached locally in `traday.sqlite`. |
| Ask the assistant | The chosen runtime can receive messages and previous turns, the current dashboard, selected records, research references, the focused journal entry or day and quoted news. Tool results can include other journal entries (`read_journal`), recent or saved news (`read_news`), enabled methods and data query results. |
| Refresh SEC filings | SEC receives the requested public resource and client identification, including a contact email if configured. |
| Configure a public JSON table with model assistance | The selected runtime can receive examples of the table contents for schema design. |
| Connect or call an MCP server | Discovery sends connection details and any configured authentication header. Calls send the chosen tool name and arguments. Returned data can become model context. |
| Test a connection | An HTTP model receives a short test message. CLI checks run the installed client’s version command. A Finnhub session key is checked with Finnhub. |

The research methods setting controls automatic access to methods. Journal and news tools have separate availability rules. The public data switch controls public sources. Model connections, local MCP services and opening links in the system browser are separate actions. A CLI running locally can still send data to its provider. Review provider settings, retention and extensions before using private information.

## Credentials

Set variables in the environment that launches Traday or choose **Open connection.env** in Settings. The file lives in the build directory listed above. The app creates it with owner-only permissions (`0600`). Its contents are plaintext. Keep it out of version control. Repository `.env.local` files are not loaded. See [the configuration template](../.env.example).

- **Model endpoint** — Set `TRADAY_BASE_URL`, `TRADAY_MODEL` and, if required, `TRADAY_API_KEY`. Settings can update the endpoint and model. To switch a keyed endpoint, update the address and key together. Refresh model detection after editing the file.
- **MCP** — Set `TRADAY_MCP_QUOTES_URL` and `TRADAY_MCP_QUOTES_TOKEN` together. Use a different name in place of `QUOTES` for each server (uppercase letters, digits and underscores). Enter the same full URL in Settings. The default header is `Authorization`, with `Bearer` added to a bare token. For a custom header enter its name only. Public servers need no variables. Removing a connection leaves the variables untouched.
- **Precedence** — Process variables take priority. Restart after changing the launch environment. An MCP URL supplied by the process requires its token in the process as well. The app reads tokens again when it connects, refreshes tools or invokes a tool.
- **Existing connections** — Reconfigure any credentials previously stored by the app. The app leaves old Keychain items alone and ignores old MCP secrets in SQLite. Older databases and backups may retain those values. For an existing authenticated MCP connection, configure its URL and token and refresh its tools. Reconnect an anonymous server to enable authentication.
- **Other services** — A Finnhub key entered in the app lasts for the session. You can also set `FINNHUB_API_KEY` in the environment or `connection.env` to enable Finnhub news, valuation metrics, earnings calendar, and analyst ratings (sent via the `X-Finnhub-Token` header). FRED, US Treasury Fiscal Data, and Stooq require no credentials. CLI clients manage their own logins.

Use trusted MCP servers and credentials with read-only access. A server supplies its own tool annotations and implementation. Approval can restrict the tools Traday calls, but cannot certify what happens on the server. Report concerns using [the private reporting channel](../SECURITY.md).
