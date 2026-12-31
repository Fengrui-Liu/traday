import { tr } from "../../lib/i18n"
import type { PolicyClause, PortfolioConstraints } from "../../lib/ipc/generated"

export type StylePresetId =
  "concentrated_alpha" | "diversified_low_turnover" | "balanced_rebalance" | "event_opportunistic"

export type StylePreset = {
  id: StylePresetId
  title: string
  summary: string
  body: string
  constraints: PortfolioConstraints
  clauses: PolicyClause[]
}

export function getStylePresets(): StylePreset[] {
  return [
    {
      id: "concentrated_alpha",
      title: tr("methods.preset.concentratedAlpha.title"),
      summary: tr("methods.preset.concentratedAlpha.summary"),
      body: tr("methods.preset.concentratedAlpha.body"),
      constraints: {
        mode: "strict",
        minCashWeightPct: 5,
        minPositionWeightPct: 5,
        maxPositionWeightPct: 25,
        maxHoldings: 10,
        maxNewPositions: 2,
        maxAdjustedPositions: 4,
        maxOneWayTurnoverPct: 25,
        maxWeightChangePctPoints: 10,
      },
      clauses: [
        {
          id: "vol-cap-alpha",
          label: tr("methods.preset.clause.volCap", { pct: 28 }),
          enforcement: "guidance",
          scope: "portfolio",
          metric: "portfolio.ewma_volatility_pct",
          op: "lte",
          threshold: 28,
          thresholdMax: null,
          filterKey: null,
          filterValue: null,
          requiredClaimKind: null,
        },
        {
          id: "require-invalidation-alpha",
          label: tr("methods.preset.clause.requireCondition"),
          enforcement: "guidance",
          scope: "research",
          metric: "research.require_claim",
          op: "require",
          threshold: null,
          thresholdMax: null,
          filterKey: null,
          filterValue: null,
          requiredClaimKind: "condition_invalidation",
        },
      ],
    },
    {
      id: "diversified_low_turnover",
      title: tr("methods.preset.diversifiedLowTurnover.title"),
      summary: tr("methods.preset.diversifiedLowTurnover.summary"),
      body: tr("methods.preset.diversifiedLowTurnover.body"),
      constraints: {
        mode: "strict",
        minCashWeightPct: 10,
        minPositionWeightPct: 2,
        maxPositionWeightPct: 10,
        maxHoldings: 25,
        maxNewPositions: 2,
        maxAdjustedPositions: 4,
        maxOneWayTurnoverPct: 12,
        maxWeightChangePctPoints: 4,
      },
      clauses: [
        {
          id: "vol-cap-lowturn",
          label: tr("methods.preset.clause.volCap", { pct: 18 }),
          enforcement: "strict",
          scope: "portfolio",
          metric: "portfolio.ewma_volatility_pct",
          op: "lte",
          threshold: 18,
          thresholdMax: null,
          filterKey: null,
          filterValue: null,
          requiredClaimKind: null,
        },
      ],
    },
    {
      id: "balanced_rebalance",
      title: tr("methods.preset.balancedRebalance.title"),
      summary: tr("methods.preset.balancedRebalance.summary"),
      body: tr("methods.preset.balancedRebalance.body"),
      constraints: {
        mode: "guidance",
        minCashWeightPct: 8,
        minPositionWeightPct: 3,
        maxPositionWeightPct: 15,
        maxHoldings: 16,
        maxNewPositions: 3,
        maxAdjustedPositions: 6,
        maxOneWayTurnoverPct: 20,
        maxWeightChangePctPoints: 6,
      },
      clauses: [
        {
          id: "vol-cap-balanced",
          label: tr("methods.preset.clause.volCap", { pct: 22 }),
          enforcement: "guidance",
          scope: "portfolio",
          metric: "portfolio.ewma_volatility_pct",
          op: "lte",
          threshold: 22,
          thresholdMax: null,
          filterKey: null,
          filterValue: null,
          requiredClaimKind: null,
        },
      ],
    },
    {
      id: "event_opportunistic",
      title: tr("methods.preset.eventOpportunistic.title"),
      summary: tr("methods.preset.eventOpportunistic.summary"),
      body: tr("methods.preset.eventOpportunistic.body"),
      constraints: {
        mode: "strict",
        minCashWeightPct: 15,
        minPositionWeightPct: 2,
        maxPositionWeightPct: 12,
        maxHoldings: 18,
        maxNewPositions: 4,
        maxAdjustedPositions: 8,
        maxOneWayTurnoverPct: 35,
        maxWeightChangePctPoints: 8,
      },
      clauses: [
        {
          id: "require-distribution-event",
          label: tr("methods.preset.clause.requireDistribution"),
          enforcement: "guidance",
          scope: "research",
          metric: "research.require_claim",
          op: "require",
          threshold: null,
          thresholdMax: null,
          filterKey: null,
          filterValue: null,
          requiredClaimKind: "distribution",
        },
      ],
    },
  ]
}
