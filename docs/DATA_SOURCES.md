# Data sources and limits

| Source | What Traday uses | Important limits |
| --- | --- | --- |
| Yahoo Finance | Daily US equity, ETF, and allowlisted index (`^VIX`, `^TNX`, `^IRX`, `^FVX`, `^TYX`, `^GSPC`, `^NDX`, `^DJI`, `^IXIC`, `^RUT`, `^SOX`, `DX-Y.NYB`) OHLCV history, journal price snapshots, and RSS headlines | Quotes can be delayed or unavailable. Missing OHLCV fields stay null rather than zero. Journal PE, forward PE, and portfolio weight remain user-entered unless queried separately. |
| SEC EDGAR | Company ticker directory, submissions catalog (`10-K`, `10-Q`, `20-F`, `6-K`, `8-K`, Form `4`), Company Facts (`us-gaap` / `ifrs-full` / `dei`), and Form 4 XML insider transactions | `reports` requires USD US-GAAP revenue and gross-profit facts from 10-Q/10-K. Use `sec_filings_list`, `sec_company_facts`, and `sec_insider_trades` for broader coverage across 8-K events, Form 4 insiders, and 20-F foreign issuers. |
| Company Financials Warehouse | Local structured warehouse (`company_financials` 33 preset accounting & guidance fields + `company_financial_metrics` dynamic KPIs) populated via AI-verified reporting (`save_company_financials`) with automatic unit scaling, accounting cross-checks, SEC XBRL matching, Point-in-Time cutoff views, and one-click batch undo | Always inspect provenance (`verification`, `source_url`, `accession`) before relying on AI-extracted or Non-GAAP figures. |
| FRED | Official keyless CSV macro time series (`DGS10`, `DGS2`, `T10Y2Y`, `FEDFUNDS`, `CPIAUCSL`, `PCEPILFE`, `PAYEMS`, `UNRATE`, `WALCL`, `M2SL`, `BAMLH0A0HYM2`, `VIXCLS`, and any valid series ID) | Missing FRED observations (`.`) are omitted rather than zero-filled. Cached locally in `macro_series`. |
| US Treasury Fiscal Data | Official keyless JSON endpoints for average Treasury interest rates (`avg_interest_rates`) and TGA operating cash balance (`tga_cash_balance`) | Publication frequency follows US Treasury schedules. Cached locally in `treasury_data`. |
| Finnhub | Optional company/market news plus valuation & profitability ratios (`finnhub_metrics`), earnings calendar (`earnings_calendar`), and monthly analyst recommendation trends (`analyst_ratings`) | Requires `FINNHUB_API_KEY`, configurable and testable directly under **Settings → Data Sources → Finnhub** (saved locally to `connection.env` with `0600` permissions, or via process env). Availability depends on account tier and rate limits. |
| Stooq | Keyless daily OHLCV CSV provider for global equities (`0700.HK`, `7203.JP`, `AZN.UK`, `SAP.DE`), global indices (`^HSI`, `^NKX`, `^DAX`), commodities/FX (`XAUUSD`, `CL.F`), and automatic fallback for US symbols when Yahoo Finance fails | Routed transparently through `price_history` / `market` and cached in the unified `stock_daily` table (`source = 'stooq'`). Subject to Stooq's daily rate limits. |
| Custom feeds and tables | Public HTTPS news subscriptions and JSON tables | The provider controls fields, availability, attribution and permitted use. Keep secrets out of URLs. |
| MCP | Streamable HTTP tools on a trusted HTTPS service or an explicit loopback endpoint | Choose tools individually in Connections. Tools without affirmative `readOnlyHint` or with suspected write actions are excluded. Refresh and review changed definitions. |

The board and assistant share a source catalog. Public data access, individual source selection and the SEC date filter affect what a query can return. Disabling a source can leave earlier results in the cache. Confirm important figures with the issuer. Review each provider’s terms before redistributing data or publishing screenshots.

## Reproduce a filings query

Use the `reports` tool with these arguments to compare the last four quarters.

```json
{"connection":"sec","symbols":["AAPL","MSFT"],"quarters":"4"}
```

Accepts one to six distinct tickers and `"4"` or `"8"` quarters. Omitting `symbols` selects MU and NVDA for the example comparison. A ticker column holds gross margin in percent. The corresponding `_end` column preserves the company's actual fiscal period end. Calendar quarters can group different fiscal periods. When a fourth quarter is derived from a full year and nine months, the result links both filings. Missing observations can appear as null. An unsupported issuer or an entirely empty comparison can return an error.

The [SEC ticker directory](https://www.sec.gov/search-filings/edgar-search-assistance/accessing-edgar-data) maps each symbol to a CIK. Traday caches it for a day and checks [SEC submissions and Company Facts](https://www.sec.gov/search-filings/edgar-application-programming-interfaces) for the requested issuers. It rejects conflicting issuer mappings. The selected filing cutoff filters `sec_filings`, `sec_submissions`, `sec_insiders`, `company_financials`, and `company_financial_metrics` by filing date. It does not change the market quote window.

The `sqlite_query` tool uses `symbols` to request synchronization for `stock_daily` and `sec_filings`. Without symbols these tables use stored observations. Supply SQL filters separately. A sync list does not restrict which rows match a query.

## SEC access and cached filings

Enter your contact email directly under **Settings → Data Sources → SEC EDGAR** (saved as `TRADAY_SEC_USER_AGENT` in `connection.env`), or set a complete client identifier containing your organization and contact via environment variable. When given just an email, Traday prepends the app name and version. A nonempty process variable takes precedence over the file. The next SEC query reads the file again. Review the [example](../.env.example) and [SEC fair access guidance](https://www.sec.gov/search-filings/edgar-search-assistance/accessing-edgar-data).

SEC can still deny a request after the client identifies itself. An automated-tool notice means you should review the declared client and the network you use. A rate-threshold notice or HTTP 429 pauses both SEC hosts for at least ten minutes. A longer `Retry-After` takes precedence. This cooldown survives a restart. See the [SEC access policy](https://www.sec.gov/about/privacy-information).

If a refresh fails because of access limits or network errors, Traday can use previously downloaded filings for the requested tickers. It checks permissions and known issuer conflicts and requires cached records for every requested ticker. The `secCache` result field contains the failure reason and the oldest retrieval time across the cached snapshots. The dashboard shows the time in the local time zone. The filing cutoff still applies. Reports retain the filing date in `asOf`. Queries that request a sync of `sec_filings` use the cached time for `asOf` when the sync fails.
