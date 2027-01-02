//! Single-source-of-truth TypeScript IPC type generator powered by `ts-rs`.
//! Run `UPDATE_IPC_TYPES=1 cargo test --locked --manifest-path apps/desktop/src-tauri/Cargo.toml ipc_generated_types_are_up_to_date`
//! whenever any exported Rust IPC struct or enum changes.
use std::path::PathBuf;
use ts_rs::{Config, TS};

const HEADER: &str = "\
// AUTO-GENERATED from Rust IPC types via `ts-rs` — DO NOT EDIT MANUALLY.
// Regenerate with:
// UPDATE_IPC_TYPES=1 cargo test --locked --manifest-path apps/desktop/src-tauri/Cargo.toml ipc_generated_types_are_up_to_date
";

fn render_ipc_types() -> String {
    let cfg = Config::new().with_large_int("number");
    let decls = [
        // Connections & external sources
        crate::sources::Endpoint::decl(&cfg),
        crate::sources::McpInput::decl(&cfg),
        crate::local_mcp::LocalMcpStatus::decl(&cfg),
        crate::model::HttpConnectionInput::decl(&cfg),
        // Local CLI brokerage detection
        crate::portfolio::brokerages::BrokerageStatus::decl(&cfg),
        crate::portfolio::brokerages::BrokerageConnectionType::decl(&cfg),
        crate::portfolio::brokerages::BrokerageDetailKind::decl(&cfg),
        crate::portfolio::brokerages::DetectedBrokerage::decl(&cfg),
        crate::portfolio::brokerages::CliBrokerageReport::decl(&cfg),
        crate::portfolio::brokerages::CliBrokeragesSnapshot::decl(&cfg),
        // Assistant approvals, slash commands, capabilities, remote scope
        crate::model::Provider::decl(&cfg),
        crate::model::approvals::ApprovalChoice::decl(&cfg),
        crate::model::SlashCommand::decl(&cfg),
        crate::model::ProviderCapabilities::decl(&cfg),
        crate::model::chat_links::Scope::decl(&cfg),
        // Market calendar & provenance graph
        crate::calendar::HorizonUnit::decl(&cfg),
        crate::links::EntityKind::decl(&cfg),
        crate::links::LinkRelation::decl(&cfg),
        crate::links::EntityLink::decl(&cfg),
        crate::links::CreateEntityLinkInput::decl(&cfg),
        crate::links::EntityLinkQuery::decl(&cfg),
        // Research methods & declarative policy clauses
        crate::methods::Kind::decl(&cfg),
        crate::methods::ConstraintMode::decl(&cfg),
        crate::methods::PolicyScope::decl(&cfg),
        crate::methods::PolicyOp::decl(&cfg),
        crate::methods::PolicyMetric::decl(&cfg),
        crate::methods::GroupFilterKey::decl(&cfg),
        crate::methods::RequiredClaimKind::decl(&cfg),
        crate::methods::PolicyClause::decl(&cfg),
        crate::methods::PortfolioConstraints::decl(&cfg),
        crate::methods::Suggestion::decl(&cfg),
        crate::methods::Method::decl(&cfg),
        crate::model::ResearchProtocol::decl(&cfg),
        // Investment journal & composable claims
        crate::journal::Stance::decl(&cfg),
        crate::journal::ResearchDirection::decl(&cfg),
        crate::journal::Conviction::decl(&cfg),
        crate::journal::PricedInStatus::decl(&cfg),
        crate::journal::ArgumentSide::decl(&cfg),
        crate::journal::ClaimAuthor::decl(&cfg),
        crate::journal::ConditionRole::decl(&cfg),
        crate::journal::ConditionStatus::decl(&cfg),
        crate::journal::PredicateOp::decl(&cfg),
        crate::journal::ScenarioOutcome::decl(&cfg),
        crate::journal::ResearchClaim::decl(&cfg),
        crate::journal::MethodLinkInput::decl(&cfg),
        crate::journal::ReviewVerdict::decl(&cfg),
        crate::journal::CatalystKind::decl(&cfg),
        crate::journal::EvidenceStatus::decl(&cfg),
        crate::journal::JournalCatalyst::decl(&cfg),
        crate::journal::JournalEntry::decl(&cfg),
        crate::journal::SharedEvent::decl(&cfg),
        crate::journal::MacroJudgment::decl(&cfg),
        crate::journal::JournalDay::decl(&cfg),
        crate::journal::JournalTicker::decl(&cfg),
        crate::journal::JournalHolding::decl(&cfg),
        crate::journal::HistoricalHoldingStatus::decl(&cfg),
        crate::journal::HistoricalHoldingCoverage::decl(&cfg),
        crate::journal::HistoricalHolding::decl(&cfg),
        crate::journal::RealizationStatus::decl(&cfg),
        crate::journal::RealizationTier::decl(&cfg),
        crate::journal::ClaimRealization::decl(&cfg),
        crate::journal::ConditionEvalStatus::decl(&cfg),
        crate::journal::ConditionEvaluation::decl(&cfg),
        crate::journal::JournalRealization::decl(&cfg),
        crate::journal::StalenessReason::decl(&cfg),
        crate::journal::EntryStaleness::decl(&cfg),
        crate::journal::JournalBundle::decl(&cfg),
        crate::journal::JournalProposal::decl(&cfg),
        crate::journal::JournalDayProposal::decl(&cfg),
        // Financial news
        crate::news::CustomFeed::decl(&cfg),
        crate::news::NewsStory::decl(&cfg),
        crate::news::NewsStatus::decl(&cfg),
        crate::news::NewsBatch::decl(&cfg),
        crate::news::NewsTranslationEntry::decl(&cfg),
        crate::news::NewsTranslateOutput::decl(&cfg),
        // Portfolio sync receipt & versioned target plans
        crate::portfolio::Broker::decl(&cfg),
        crate::portfolio::PlanAllocation::decl(&cfg),
        crate::portfolio::PlanDiffRow::decl(&cfg),
        crate::portfolio::ScenarioBridge::decl(&cfg),
        crate::portfolio::PortfolioPlan::decl(&cfg),
        crate::portfolio::PortfolioPlanComparison::decl(&cfg),
        crate::portfolio::PortfolioPlanProposal::decl(&cfg),
        crate::portfolio::PortfolioDiffAdded::decl(&cfg),
        crate::portfolio::PortfolioDiffRemoved::decl(&cfg),
        crate::portfolio::PortfolioDiffChanged::decl(&cfg),
        crate::portfolio::PortfolioHoldingSummary::decl(&cfg),
        crate::portfolio::PortfolioCashSummary::decl(&cfg),
        crate::portfolio::PortfolioSummary::decl(&cfg),
        crate::portfolio::PortfolioDiff::decl(&cfg),
        crate::portfolio::PortfolioReceipt::decl(&cfg),
    ];

    let mut out = String::from(HEADER);
    for decl in decls {
        out.push('\n');
        out.push_str("export ");
        out.push_str(decl.trim());
        out.push('\n');
    }
    out
}

fn target_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../src/lib/ipc/generated.ts")
}

#[test]
fn ipc_generated_types_are_up_to_date() {
    let expected = render_ipc_types();
    let path = target_path();
    if std::env::var_os("UPDATE_IPC_TYPES").is_some() {
        std::fs::write(&path, &expected).expect("write generated IPC types");
    }
    let actual = std::fs::read_to_string(&path).unwrap_or_default();
    assert_eq!(
        actual, expected,
        "IPC TypeScript bindings at {} are out of date. Run:\nUPDATE_IPC_TYPES=1 cargo test --locked --manifest-path apps/desktop/src-tauri/Cargo.toml ipc_generated_types_are_up_to_date",
        path.display()
    );
}
