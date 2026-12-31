use super::{map_sec_error, sec_context, FactGroup};
use crate::{model::Result, sources::Sources, warehouse::Stamp};
use chrono::NaiveDate;
use serde_json::{json, Value};
use std::collections::BTreeSet;

const PRESET_CONCEPTS: &[(&str, &str, &[&str])] = &[
    (
        "income",
        "revenue",
        &[
            "RevenueFromContractWithCustomerExcludingAssessedTax",
            "Revenues",
            "SalesRevenueNet",
            "Revenue",
        ],
    ),
    (
        "income",
        "cost_of_revenue",
        &["CostOfGoodsAndServicesSold", "CostOfRevenue", "CostOfSales"],
    ),
    ("income", "gross_profit", &["GrossProfit"]),
    (
        "income",
        "r_and_d",
        &[
            "ResearchAndDevelopmentExpense",
            "ResearchAndDevelopmentExpenseExcludingAcquiredInProcessCost",
        ],
    ),
    (
        "income",
        "sga",
        &[
            "SellingGeneralAndAdministrativeExpense",
            "GeneralAndAdministrativeExpense",
        ],
    ),
    (
        "income",
        "operating_income",
        &["OperatingIncomeLoss", "ProfitLossFromOperatingActivities"],
    ),
    ("income", "net_income", &["NetIncomeLoss", "ProfitLoss"]),
    (
        "income",
        "eps_basic",
        &["EarningsPerShareBasic", "BasicEarningsLossPerShare"],
    ),
    (
        "income",
        "eps_diluted",
        &["EarningsPerShareDiluted", "DilutedEarningsLossPerShare"],
    ),
    (
        "income",
        "sbc",
        &[
            "ShareBasedCompensation",
            "AllocatedShareBasedCompensationExpense",
        ],
    ),
    (
        "cashflow",
        "operating_cash_flow",
        &[
            "NetCashProvidedByUsedInOperatingActivities",
            "CashFlowsFromUsedInOperatingActivities",
        ],
    ),
    (
        "cashflow",
        "capex",
        &[
            "PaymentsToAcquirePropertyPlantAndEquipment",
            "PaymentsToAcquireProductiveAssets",
            "PurchaseOfPropertyPlantAndEquipmentClassifiedAsInvestingActivities",
        ],
    ),
    (
        "cashflow",
        "share_buybacks",
        &["PaymentsForRepurchaseOfCommonStock"],
    ),
    (
        "cashflow",
        "dividends_paid",
        &["PaymentsOfDividends", "PaymentsOfDividendsCommonStock"],
    ),
    (
        "balance",
        "cash_and_short_term_investments",
        &[
            "CashCashEquivalentsAndShortTermInvestments",
            "CashAndCashEquivalentsAtCarryingValue",
            "CashAndCashEquivalents",
        ],
    ),
    (
        "balance",
        "total_debt",
        &[
            "LongTermDebtAndCapitalLeaseObligations",
            "LongTermDebt",
            "DebtCurrent",
        ],
    ),
    (
        "balance",
        "accounts_receivable",
        &[
            "AccountsReceivableNetCurrent",
            "TradeAndOtherCurrentReceivables",
        ],
    ),
    ("balance", "inventory", &["InventoryNet", "Inventories"]),
    (
        "balance",
        "deferred_revenue",
        &[
            "ContractWithCustomerLiabilityCurrent",
            "DeferredRevenueCurrent",
            "ContractWithCustomerLiability",
        ],
    ),
    ("balance", "total_assets", &["Assets"]),
    ("balance", "total_liabilities", &["Liabilities"]),
    (
        "balance",
        "stockholders_equity",
        &["StockholdersEquity", "Equity"],
    ),
    (
        "balance",
        "shares_diluted",
        &[
            "WeightedAverageNumberOfDilutedSharesOutstanding",
            "EntityCommonStockSharesOutstanding",
        ],
    ),
];

pub(crate) fn extract_company_facts(
    data: &Value,
    group: FactGroup,
    custom_concepts: &[String],
    periods: usize,
    cutoff: NaiveDate,
) -> Vec<Value> {
    let cutoff_s = cutoff.to_string();
    let mut rows = Vec::new();
    let mut targets: Vec<(String, Vec<String>)> = Vec::new();
    if !custom_concepts.is_empty() {
        for c in custom_concepts {
            let trimmed = c.trim();
            if !trimmed.is_empty() && trimmed.len() <= 128 {
                targets.push((trimmed.to_owned(), vec![trimmed.to_owned()]));
            }
        }
    } else {
        for &(grp, field, tags) in PRESET_CONCEPTS {
            let include = match group {
                FactGroup::All => true,
                FactGroup::Income => grp == "income",
                FactGroup::Cashflow => grp == "cashflow",
                FactGroup::Balance => grp == "balance",
            };
            if include {
                targets.push((
                    field.to_owned(),
                    tags.iter().map(|s| (*s).to_owned()).collect(),
                ));
            }
        }
    }

    for (field, tags) in targets {
        let mut found_for_field = Vec::new();
        for tag in &tags {
            for taxonomy in ["us-gaap", "ifrs-full", "dei"] {
                let Some(units) = data["facts"][taxonomy][tag]["units"].as_object() else {
                    continue;
                };
                for (unit, list) in units {
                    let Some(arr) = list.as_array() else {
                        continue;
                    };
                    let mut candidates: Vec<&Value> = arr
                        .iter()
                        .filter(|item| {
                            let form = item["form"].as_str().unwrap_or("");
                            let filed = item["filed"].as_str().unwrap_or("");
                            matches!(
                                form,
                                "10-Q" | "10-Q/A" | "10-K" | "10-K/A" | "20-F" | "20-F/A" | "6-K"
                            ) && !filed.is_empty()
                                && filed <= cutoff_s.as_str()
                                && item["end"].is_string()
                                && item["val"].is_number()
                        })
                        .collect();
                    candidates.sort_by(|a, b| {
                        let ka = (
                            a["end"].as_str().unwrap_or(""),
                            a["filed"].as_str().unwrap_or(""),
                        );
                        let kb = (
                            b["end"].as_str().unwrap_or(""),
                            b["filed"].as_str().unwrap_or(""),
                        );
                        kb.cmp(&ka)
                    });
                    // Deduplicate by (start, end, fp) keeping latest filing
                    let mut seen = BTreeSet::new();
                    for item in candidates {
                        let start = item["start"].as_str().unwrap_or("").to_owned();
                        let end = item["end"].as_str().unwrap_or("").to_owned();
                        let fp = item["fp"].as_str().unwrap_or("").to_owned();
                        if !seen.insert((start.clone(), end.clone(), fp.clone())) {
                            continue;
                        }
                        found_for_field.push(json!({
                            "field": field,
                            "tag": tag,
                            "taxonomy": taxonomy,
                            "unit": unit,
                            "form": item["form"],
                            "fy": item["fy"],
                            "fp": fp,
                            "start": item["start"],
                            "end": end,
                            "filed": item["filed"],
                            "accession": item["accn"],
                            "val": item["val"],
                        }));
                        if found_for_field.len() >= periods {
                            break;
                        }
                    }
                    if !found_for_field.is_empty() {
                        break;
                    }
                }
                if !found_for_field.is_empty() {
                    break;
                }
            }
            if !found_for_field.is_empty() {
                break;
            }
        }
        rows.extend(found_for_field);
    }
    rows
}

pub(crate) async fn fetch_company_facts_context(
    sources: &Sources,
    epoch: u64,
    symbol: &str,
    group: FactGroup,
    custom_concepts: &[String],
    periods: usize,
    cutoff: NaiveDate,
) -> Result<Value> {
    const HOST: &str = "data.sec.gov";
    let (http, cik) = sec_context(sources, epoch, symbol).await?;
    let key = format!("sec/facts-raw/{symbol}");
    let _guard = sources.warehouse.lock(&key).await;
    let req = http.get(format!(
        "https://{HOST}/api/xbrl/companyfacts/CIK{cik:010}.json"
    ));
    let (body, _stamp) = sources
        .download(epoch, HOST, req, &Stamp::default(), 3600, 24 * 1024 * 1024)
        .await
        .map_err(|e| map_sec_error(symbol, e))?;
    let data = body.ok_or("error.secMissing")?;
    let custom = custom_concepts.to_vec();
    let rows = tokio::task::spawn_blocking(move || {
        extract_company_facts(&data, group, &custom, periods, cutoff)
    })
    .await
    .map_err(|_| "error.secParse")?;
    let as_of = rows
        .iter()
        .filter_map(|r| r["filed"].as_str())
        .max()
        .unwrap_or("")
        .to_owned();
    Ok(json!({
        "symbol": symbol,
        "cik": cik,
        "asOf": as_of,
        "rows": rows,
    }))
}
