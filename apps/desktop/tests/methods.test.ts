import { describe, it, expect } from "vitest"
import { tagsOf } from "../src/lib/tags"
import {
  fresh,
  matchesMethod,
  reviewDraft,
  selectActiveProfile,
  tabForMethodKind,
  type Review,
} from "../src/features/methods/methods"
import {
  createEmptyClause,
  METRICS_BY_SCOPE,
  normalizeClausesForSave,
  patchPolicyClause,
  REQUIRED_CLAIM_KINDS,
} from "../src/features/methods/PolicyClausesEditor"
import { getStylePresets } from "../src/features/methods/presets"

const example: Review = {
  kind: "experience",
  key: "turn",
  title: "检查库存",
  body: "核查库存增速",
  quote: "常常漏掉库存",
  scope: "制造业",
}

describe("研究方法", () => {
  it("手动和对话共用内容结构，新建议只作为未启用的草稿", () => {
    const { value, original } = reviewDraft([], example)
    expect(original).toBeUndefined()
    expect(value.enabled).toBe(false)
    expect(value.revision).toBe(0)
    expect(value).not.toHaveProperty("key")
    expect(value.quote).toBe(example.quote)
    expect(value.clauses).toEqual([])
    const saved = { ...value, revision: 1 }
    expect(reviewDraft([saved], example).original).toEqual(saved)
  })
  it("核对引用版本，明确指定时只修订该条", () => {
    const original = { ...fresh("experience"), title: "旧方法", body: "旧内容", revision: 4 }
    const proposal = { ...example, target: { id: original.id, revision: 4 } }
    const result = reviewDraft([original], proposal)
    expect(result.value.id).toEqual(original.id)
    expect(result.value.body).toEqual(example.body)
    expect(() => reviewDraft([], proposal)).toThrow("已变化")
    expect(() => reviewDraft([{ ...original, revision: 5 }], proposal)).toThrow("已变化")
    expect(() => reviewDraft([original], { ...proposal, kind: "profile" })).toThrow("已变化")
  })
  it("新增画像偏好保留已经保存的原文", () => {
    const current = { ...fresh("profile"), body: "旧偏好", revision: 1 }
    const result = reviewDraft([current], { ...example, kind: "profile" })
    expect(result.value.id).toBe(current.id)
    expect(result.value.body).toBe("旧偏好\n\n" + example.body)
  })
  it("跨字段分词搜索并去除重复标签", () => {
    const tags = tagsOf("现金，现金、利润 盈利")
    expect(tags).toEqual(["现金", "利润", "盈利"])
    const item = { ...fresh("rule"), title: "营运效率", body: "季度变化", tags, group: "硬件", scope: "MU" }
    expect(matchesMethod(item, "硬件 季度 利润 mu")).toBe(true)
    expect(matchesMethod(item, "行业 现金")).toBe(false)
  })
  it("提供 4 套风格预设并包含现金下限与声明式策略条款", () => {
    const presets = getStylePresets()
    expect(presets).toHaveLength(4)
    for (const p of presets) {
      expect(p.title.length).toBeGreaterThan(0)
      expect(p.body.length).toBeGreaterThan(0)
      expect(p.constraints.minCashWeightPct).toBeGreaterThan(0)
      expect(p.clauses.length).toBeGreaterThan(0)
      for (const c of p.clauses) {
        expect(METRICS_BY_SCOPE[c.scope]).toContain(c.metric)
        if (c.scope === "research") {
          expect(c.op).toBe("require")
          expect(REQUIRED_CLAIM_KINDS).toContain(c.requiredClaimKind)
        } else {
          expect(c.op).not.toBe("require")
          expect(typeof c.threshold).toBe("number")
        }
      }
    }
  })
  it("策略条款编辑：删除再新增不会产生重复 ID，切换非区间操作符会清空 thresholdMax", () => {
    const c1 = createEmptyClause([])
    const c2 = createEmptyClause([c1])
    expect(c1.id).not.toBe(c2.id)
    // Deleting the first row and adding a new row must never collide with c2.id.
    const c3 = createEmptyClause([c2])
    expect(c3.id).not.toBe(c2.id)

    const ranged = patchPolicyClause(c2, { op: "between", threshold: 10, thresholdMax: 25 })
    expect(ranged.thresholdMax).toBe(25)
    const backToLte = patchPolicyClause(ranged, { op: "lte" })
    expect(backToLte.op).toBe("lte")
    expect(backToLte.thresholdMax).toBeNull()

    const backToGte = patchPolicyClause(ranged, { op: "gte" })
    expect(backToGte.op).toBe("gte")
    expect(backToGte.thresholdMax).toBeNull()

    // Save normalization strips stale thresholdMax and repairs duplicate IDs if any existed.
    const normalized = normalizeClausesForSave([
      { ...ranged, id: "dup", label: "First", op: "lte", thresholdMax: 30 },
      { ...c3, id: "dup", label: "Second" },
      { ...c1, label: "   " },
    ])
    expect(normalized).toHaveLength(2)
    expect(normalized[0].thresholdMax).toBeNull()
    expect(normalized[0].id).not.toBe(normalized[1].id)
  })
  it("将历史经验记录平滑映射到研究规则标签页", () => {
    // Legacy experience records route cleanly into the Rules tab.
    expect(tabForMethodKind("strategy")).toBe("strategy")
    expect(tabForMethodKind("rule")).toBe("rule")
    expect(tabForMethodKind("experience")).toBe("rule")
    expect(tabForMethodKind("profile")).toBe("profile")
  })
  it("多投资画像并存时完整保留访问并按选中 ID 定位", () => {
    const p1 = { ...fresh("profile"), title: "核心稳健组合", body: "偏低波动" }
    const p2 = { ...fresh("profile"), title: "事件机会账户", body: "高现金机动" }
    const rule = { ...fresh("rule"), title: "检查库存", body: "关注存货增速" }

    const defaultPick = selectActiveProfile([rule, p1, p2], "")
    expect(defaultPick.profiles).toEqual([p1, p2])
    expect(defaultPick.active).toEqual(p1)

    const secondPick = selectActiveProfile([rule, p1, p2], p2.id)
    expect(secondPick.profiles).toEqual([p1, p2])
    expect(secondPick.active).toEqual(p2)

    const missingPick = selectActiveProfile([rule, p1, p2], "unknown-id")
    expect(missingPick.active).toEqual(p1)

    expect(selectActiveProfile([rule], "")).toEqual({ profiles: [], active: undefined })
  })
})
