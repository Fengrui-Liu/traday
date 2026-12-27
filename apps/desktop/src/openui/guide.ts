import { createContext, createElement, useContext, type ComponentType, type ReactNode } from "react"
import { z } from "zod/v4"
import { generateSystemPrompt, type ElementNode } from "@openuidev/lang-core"
import { defineComponent } from "@openuidev/react-lang"
import {
  library as intelligent,
  additionalRules as intelligentRules,
} from "@openuidev/intelligent-ui-library"
import { library as dashboard, promptOptions } from "@openuidev/dashboard-library"
import { financeComponentNames, financeComponents } from "./components.ts"
import { financeFunctions } from "./functions.ts"

export const versions = { "intelligent-ui": "0.0.6", dashboard: "1.2.0" } as const
export type LibraryId = keyof typeof libraries
export const excluded = new Set([
  "HtmlView",
  "Image",
  "Link",
  "YouTube",
  "Markdown",
  "Timer",
  "Form",
  "Button",
  "Pressable",
  "IconButton",
  "DatePicker",
  "Input",
  "TextArea",
  "Svg",
  "Celebration",
])

// One Renderer per board. Pinned chat views join the native Card content slot,
// sharing the dashboard's query graph and state, never a nested source string.
const chat = intelligent.extend({
  components: {
    remove: [...excluded],
    add: [...financeComponents],
    override: [
      {
        ...intelligent.components.Text,
        description:
          "Paragraph with **bold**, *italic*, `code` or inline components. Cite sources by name only. No URLs, clickable links or instructions to click sources.",
      },
    ],
  },
  functions: {
    add: [...financeFunctions],
  },
})
export const chatAliases = new Map(
  [...Object.keys(chat.components), ...Object.keys(chat.functions)]
    .filter((name) => name in dashboard.components)
    .map((name) => [name, "Chat" + name]),
)
const views = Object.values(chat.components).map((c) => {
  if (c.name === "Col" || financeComponentNames.has(c.name)) return { component: c, slots: ["Card.content"] }
  const name = chatAliases.get(c.name)
  return name ? defineComponent({ ...c, name, props: c.props.clone() }) : c
})
export const TileSlot = createContext<ComponentType<{ id: string; children: ReactNode }> | null>(null)
export type PanelBox = { x: number; y: number; w: number; h: number }
export type PanelView = PanelBox & { id: string; content: ReactNode }
export const GridSlot = createContext<ComponentType<{ items: PanelView[] }> | null>(null)
const panel = defineComponent({
  name: "Panel",
  props: z.object({
    item: z.union([dashboard.components.Card.ref, dashboard.components.Kpis.ref]),
    x: z.number().int(),
    y: z.number().int(),
    w: z.number().int(),
    h: z.number().int(),
  }),
  description: "One independently positioned Card or Kpis in the 24-column dashboard grid.",
  component: ({ props, renderNode }) => renderNode(props.item),
})
const native = dashboard.extend({
  components: { add: [...views, { component: panel, slots: ["Section.rows"] }] },
  functions: {
    add: Object.values(chat.functions)
      .filter((f) => !["Random", "Pick", "Shuffle"].includes(f.name))
      .map((f) => ({ ...f, name: chatAliases.get(f.name) ?? f.name })),
  },
})
function decorate(base: (typeof native.components)[string]) {
  return {
    ...base,
    component: function WithTools(props: Parameters<typeof base.component>[0]) {
      const Slot = useContext(TileSlot)
      const view = createElement(base.component, props)
      return Slot && props.statementId && (base.name !== "Col" || props.statementId === "root")
        ? createElement(Slot, { id: props.statementId, children: view })
        : view
    },
  }
}
// Keep OpenUI's Dashboard and its renderer context. Only the arrangement
// of the sections' children is delegated to the shared interactive surface.
const root = native.components.Dashboard
function GridDashboard(input: Parameters<typeof root.component>[0]) {
  const Grid = useContext(GridSlot)
  const { renderNode } = input
  return createElement(root.component, {
    ...input,
    renderNode(children: unknown) {
      if (!Grid || !Array.isArray(children)) return renderNode(children)
      const filters = children.filter((c) => c.typeName === "FilterBar")
      const items = children
        .filter((c) => c.typeName === "Section")
        .flatMap((section: ElementNode) =>
          (section.props.rows as ElementNode[]).map((p, index) => {
            const { item, x, y, w, h } = p.props as PanelBox & { item: ElementNode }
            const withTitle = index === 0 && (section.props.title || section.props.description)
            return {
              id: item.statementId!,
              x,
              y,
              w,
              h,
              content: renderNode(withTitle ? { ...section, props: { ...section.props, rows: [p] } } : p),
            }
          }),
        )
      return [filters.length ? renderNode(filters) : null, createElement(Grid, { key: "panels", items })]
    },
  })
}
export const libraries = {
  "intelligent-ui": chat.extend({ components: { override: [decorate(chat.components.Col)] } }),
  dashboard: native.extend({
    components: {
      override: [
        { ...root, component: GridDashboard },
        ...["Card", "Kpis"].map((name) => decorate(native.components[name])),
      ],
    },
  }),
}

// Use the upstream dashboard prompt generator. Transport is structured JSON,
// so source contains only the generated program or the incremental patch.
const dashboardPrompt = generateSystemPrompt({
  library: libraries.dashboard.toSpec(),
  promptOptions: {
    ...promptOptions,
    examples: [],
    editMode: true,
    bindings: true,
    additionalRules: promptOptions.additionalRules!.filter(
      (r) => !r.startsWith("Without a data tool") && !r.startsWith("Dashboard holds"),
    ),
  },
})
export const guide = [
  "dashboard / OpenUI Lang",
  dashboardPrompt,
  "图表中以纯文字注明来源名称。禁止在 source 中放入网址、链接、链接列或引导点击来源的文字。需要给出网址时写在聊天回复 text 中。",
  "Dashboard 的第一个子元素可选 FilterBar，之后为 Section。每个 Section 第二参数放 Panel 列表，每个 Panel 包一个命名的 Card 或 Kpis。所有分区共用 24 列网格。Panel(item, x, y, w, h) 的整数坐标从左上角 (0,0) 开始，宽 6–24 列且 x+w≤24，高 8–96 格，每格 24px，常用 16 格。Card 内的 width 固定 full。移动或调整尺寸只改目标 Panel，保留其余卡片宽高和查询。删除从 Section 移除目标 Panel 引用。",
  "内置投研纯函数（前端即时计算，无需 openui_create_script）：@Normalize(values, base?) 归一为基期 100；@ReturnSeries(values) 累计涨跌幅%；@SMA(values, n) 严格简单均线；@EMA(values, n) 指数均线；@Drawdown(values) 动态回撤%；@RSI(values, n?) 相对强弱指标；@RiskMetrics(values, periodsPerYear?) 一次返回 totalReturnPct、maxDrawdownPct、annualizedVolPct、cagrPct、sharpeApprox、peak、trough；@ValuationPercentile(values, current?) 返回 min、p25、median、p75、max、percentile。估值/历史区间分位优先用 ValuationBand；有 OHLC 字段时可用 Candlestick 展示 K 线、成交量与均线叠加。",
  "已固定的聊天内容可以出现在 Card 的 content 数组内的 Col 中。仅在 Col 中使用下方聊天库，Row、Card、Table 在此分别名为 ChatRow、ChatCard、ChatTable，@Split 在此使用 @ChatSplit。保留已有的查询和状态名。",
  "intelligent-ui / 独立聊天图，根为 Col，使用原始组件名。",
  ...Object.entries(chat.toSpec().components)
    .filter(([name]) => chatAliases.has(name))
    .map(([, c]) => c.signature),
  ...intelligentRules.filter((r) =>
    ["$variable defaults", "cond ? a : b", "Derive rows once", "Format money"].some((p) => r.startsWith(p)),
  ),
].join("\n")
