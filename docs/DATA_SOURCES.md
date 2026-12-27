# Data sources and limits

| Source | What Traday uses | Important limits |
| --- | --- | --- |
| Yahoo Finance | Daily US equity and ETF price history, journal price snapshots and RSS headlines | Quotes can be delayed or unavailable. A missing price is not zero. Journal PE, forward PE and portfolio weight are entered by the user. |
| SEC EDGAR | Company ticker directory, submissions and Company Facts | Requires a unique ticker mapping and usable USD US-GAAP revenue and gross-profit facts from 10-Q or 10-K reports. Foreign filings, some sectors and nonstandard tags may lack coverage. |
| Finnhub | Optional company and market news | Requires a key. Availability depends on account access and quotas. |
| Custom feeds and tables | Public HTTPS news subscriptions and JSON tables | The provider controls fields, availability, attribution and permitted use. Keep secrets out of URLs. |
| MCP | Streamable HTTP tools on a trusted HTTPS service or an explicit loopback endpoint | Choose tools individually in Connections. Tools without affirmative `readOnlyHint` or with suspected write actions are excluded. Refresh and review changed definitions. |

The board and assistant share a source catalog. Public data access, individual source selection and the SEC date filter affect what a query can return. Disabling a source can leave earlier results in the cache. Confirm important figures with the issuer. Review each provider’s terms before redistributing data or publishing screenshots.

## Reproduce a filings query

Use the `reports` tool with these arguments to compare the last four quarters.

```json
{"connection":"sec","symbols":["AAPL","MSFT"],"quarters":"4"}
```

Accepts one to six distinct tickers and `"4"` or `"8"` quarters. Omitting `symbols` selects MU and NVDA for the example comparison. A ticker column holds gross margin in percent. The corresponding `_end` column preserves the company's actual fiscal period end. Calendar quarters can group different fiscal periods. When a fourth quarter is derived from a full year and nine months, the result links both filings. Missing observations can appear as null. An unsupported issuer or an entirely empty comparison can return an error.

The [SEC ticker directory](https://www.sec.gov/search-filings/edgar-search-assistance/accessing-edgar-data) maps each symbol to a CIK. Traday caches it for a day and checks [SEC submissions and Company Facts](https://www.sec.gov/search-filings/edgar-application-programming-interfaces) for the requested issuers. It rejects conflicting issuer mappings. The selected filing cutoff filters by filing date. It does not change the market quote window.

The `sqlite_query` tool uses `symbols` to request synchronization for `stock_daily` and `sec_filings`. Without symbols these tables use stored observations. Supply SQL filters separately. A sync list does not restrict which rows match a query.

## SEC access and cached filings

Select **Settings → Manage Connections → SEC EDGAR → Open connection.env**. Set `TRADAY_SEC_USER_AGENT` to a contact email or a complete client identifier containing your organization and contact. When given just an email, Traday prepends the app name and version. A nonempty process variable takes precedence over the file. The next SEC query reads the file again. Review the [example](../.env.example) and [SEC fair access guidance](https://www.sec.gov/search-filings/edgar-search-assistance/accessing-edgar-data).

SEC can still deny a request after the client identifies itself. An automated-tool notice means you should review the declared client and the network you use. A rate-threshold notice or HTTP 429 pauses both SEC hosts for at least ten minutes. A longer `Retry-After` takes precedence. This cooldown survives a restart. See the [SEC access policy](https://www.sec.gov/about/privacy-information).

If a refresh fails because of access limits or network errors, Traday can use previously downloaded filings for the requested tickers. It checks permissions and known issuer conflicts and requires cached records for every requested ticker. The `secCache` result field contains the failure reason and the oldest retrieval time across the cached snapshots. The dashboard shows the time in the local time zone. The filing cutoff still applies. Reports retain the filing date in `asOf`. Queries that request a sync of `sec_filings` use the cached time for `asOf` when the sync fails.
