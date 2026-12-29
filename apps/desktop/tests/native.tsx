// Compiled only by the isolated macOS WKWebView test target.
import { invoke } from "@tauri-apps/api/core"
import { add, initial } from "../src/features/boards/board"
import type { Snapshot } from "../src/lib/workspace"
import { preview } from "../src/features/boards/dashboardPlan"
import { boot } from "../src/app/workspaceSession"
import { listTools, query, setSource } from "../src/lib/ipc"
import { listJournal, journalEntryHistory } from "../src/lib/ipc/journal"
import { dashboardInterpreter } from "../src/openui/dataTools"
import { liveWorkspace, pricesWorkspace } from "./liveWorkspace"
const pricesOnly = import.meta.env.VITE_CARD_TOOLS === "prices"
const runCardTools = pricesOnly || import.meta.env.VITE_CARD_TOOLS === "1"

const sleep = (ms: number) => new Promise<void>((r) => setTimeout(r, ms))
const status = (msg: string) => (document.title = "TEST " + msg)
const get = (s: string, root: ParentNode = document) => root.querySelector<HTMLElement>(s)
function assert(v: unknown, message: string): asserts v {
  if (!v) throw Error(message)
}
async function wait(s: string, attempts = 120) {
  for (let i = 0; i < attempts; i++) {
    const el = get(s)
    if (el) return el
    await sleep(50)
  }
  throw Error("timeout " + s + " " + document.body.innerText.slice(-100))
}
function click(label: string) {
  const button = Array.from(document.querySelectorAll<HTMLButtonElement>('button,[role="menuitem"]')).find(
    (b) => b.textContent?.trim().startsWith(label) || b.getAttribute("aria-label") === label,
  )
  assert(button && !button.disabled, "找不到按钮 " + label)
  if (button.matches('[aria-haspopup="menu"]'))
    button.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true }))
  else button.click()
}
const generating = () => !!get('.agent button[aria-label="Cancel message"]')
async function verifyProvider() {
  const model = await wait(".agent .assistant-model")
  assert(model.innerText === "本机 Codex", "未选择本机 Codex " + model.innerText)
}
const cardView = ":is(.openui-dashboard-card, .openui-dashboard-kpis)"
const sourceButton = '.surface-heading [aria-label="All sources"]'
const newTile = ".scroller .tile:not([data-card=marketCard], [data-card=marginCard])"

function checkNativeContent(root: HTMLElement) {
  assert(!get(".quote, .receipt, .source-link", root), "图表仍带有应用添加的行情或来源说明")
  assert(!root.innerText.includes("SEC 申报明细"), "图表仍带有额外申报表")
}

async function renderedCard(selector: string) {
  const view = await wait(selector + " " + cardView, 1200)
  const frame = view.closest<HTMLElement>(".tile, .surface")
  assert(frame, "找不到图表容器 " + selector)
  checkNativeContent(frame)
  return view
}

// The OpenUI inspector exposes the actual request and result without
// duplicating them in the card or adding test attributes to production.
async function inspectSource(selector: string, name: string) {
  const root = await wait(selector, 500)
  const expand = root.matches(".tile")
  if (expand) {
    await renderedCard(selector)
    get('[aria-label="放大"]', root)!.click()
    await renderedCard(".big-chart")
  }
  const scope = expand ? ".big-chart" : selector
  const button = await wait(scope + " " + sourceButton)
  button.click()
  const menu = await wait("[data-openui-sources-menu]")
  await wait("[data-openui-sources-menu] [data-source]")
  const match = [...menu.querySelectorAll<HTMLElement>("[data-source]")].find((el) =>
    el.textContent?.includes(name),
  )
  assert(match, "未找到数据源 " + name + " " + menu.innerText)
  match.click()
  await wait("[data-openui-sources-menu] table tbody tr", 1200)
  const result = {
    request: get("pre", menu)?.innerText ?? "",
    text: menu.innerText,
    count: menu.querySelectorAll("table tbody tr").length,
  }
  get('[aria-label="Close"]', menu)!.click()
  await sleep(270)
  checkNativeContent(await wait(scope))
  if (expand) await inArea(".host-dialog", "关闭")
  return result
}

function visibleComposer() {
  return [...document.querySelectorAll<HTMLTextAreaElement>(".agent textarea")].find(
    (el) => el.offsetWidth > 0 && el.offsetHeight > 0 && !el.closest("[inert]"),
  )
}
async function input(text: string) {
  await wait(".agent textarea")
  const composer = visibleComposer()
  assert(composer, "没有可见的助手输入框")
  const set = Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")!.set!
  set.call(composer, text)
  composer.dispatchEvent(new Event("input", { bubbles: true }))
  await sleep(120)
  const enter = (isComposing: boolean) =>
    composer.dispatchEvent(
      new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true, isComposing }),
    )
  enter(true)
  await sleep(100)
  assert(!generating() && composer.value === text, "组字期间误发")
  enter(false)
}
async function sharedChat() {
  await inArea(".chat", "新对话")
  await sleep(450)
  const model = await wait(".agent .assistant-model")
  assert(model.textContent?.trim() === "本机 Codex", "模型标签不匹配 " + model.outerHTML.slice(0, 120))
  const first = "跨端续聊验收。记住代号「竹林六号」，只说「记下了」，不调用工具。"
  const text = () => get(".openui-agent-thread-messages")?.innerText ?? ""
  async function until(condition: () => boolean) {
    for (let i = 0; i < 2000; i++) {
      if (condition()) return
      if (get(".codex-sync-error")) throw Error(get(".codex-sync-error")!.innerText)
      if (i === 500) status("waiting for chat reply")
      await sleep(60)
    }
    throw Error("会话超时 " + text().slice(-200))
  }
  if (!sessionStorage.getItem("chat-reload")) {
    await inArea(".chat", "新对话")
    await sleep(250)
    await input(first)
    await until(() => !generating() && text().includes("记下了") && text().split("记下了").length >= 3)
    await sleep(650)
    status("persistent Codex first turn")
    sessionStorage.setItem("chat-reload", "yes")
    location.reload()
    return
  }
  await inArea(".chat", "新对话")
  await sleep(300)
  assert(!text().includes("竹林六号"), "新对话继承了历史")
  click("Open sidebar")
  const row = await wait(".openui-agent-thread-button-title", 600)
  assert(row.innerText.includes("跨端续聊验收"), "历史标题不匹配")
  row.click()
  await until(() => text().includes("竹林六号") && text().split("记下了").length >= 3)
  status("persistent Codex reloaded")
  await sleep(350)
  await input("请只回答我先前的四字代号，不调用工具。")
  await until(() => !generating() && text().split("竹林六号").length === 3)
  await sleep(700)
  assert(text().split("竹林六号").length === 3, "历史被重复追加")
  await input("请用一张可固定的纯文字卡片展示「接续成功」，只用这四个字，不取数，不修改看板。")
  await until(() => !generating() && !!get(".proposal")?.innerText.includes("接续成功"))
  await sleep(900)
  assert(!!get(".proposal .pin"), "刷新历史时丢失了可操作的预览")
  await inArea(".chat", "新对话")
  await sleep(350)
  click("Open sidebar")
  await wait(".openui-agent-thread-button-title")
  assert(document.querySelectorAll(".openui-agent-thread-button-title").length === 1, "续聊拆分成多条会话")
  get(".openui-agent-thread-button-title")!.click()
  await wait(".proposal .pin")
  status("PASS one Codex thread, reload, reply, tool preview and new chat isolation")
}

async function live() {
  await verifyProvider()
  status("start fresh thread")
  await inArea(".chat", "新对话")
  await sleep(250)
  const start = performance.now()
  await input("对比 MU、NVDA、AMD 和基准 SPY 的走势，能切换周期")
  status("question submitted")
  for (let i = 0; i < 2800; i++) {
    if (i % 150 === 10) status("waiting " + i + " " + get(".chat")!.innerText.slice(-110))
    if (get(".proposal " + sourceButton)) break
    if (get(".proposal .notice") || (i > 60 && !generating() && !get(".proposal")))
      throw Error("生成失败 " + get(".chat")!.innerText.slice(-180))
    await sleep(55)
  }
  await inspectSource(".proposal", "Yahoo Finance")
  status("Codex interactive ms=" + Math.round(performance.now() - start))
  const rail = (await wait(".agent")).getBoundingClientRect()
  const card = (await wait(".proposal")).getBoundingClientRect()
  status(
    "rail " +
      rail.width +
      " card " +
      [card.left - rail.left, card.right - rail.right] +
      " tile overflow " +
      [...document.querySelectorAll(".tile > .openui-dashboard-card")].map(
        (n) => n.scrollHeight - n.clientHeight,
      ),
  )
  assert(card.left >= rail.left - 1 && card.right <= rail.right + 1, "聊天卡片裁切")
  for (const w of [280, 336, 368]) {
    get(".chat")!.style.width = w + "px"
    await sleep(200)
    const outer = get(".agent")!.getBoundingClientRect()
    const inner = get(".proposal")!.getBoundingClientRect()
    const text = visibleComposer()!.getBoundingClientRect()
    assert(
      inner.left >= outer.left - 1 && inner.right <= outer.right + 1 && text.right <= outer.right,
      "窄栏裁切 " + w,
    )
  }

  get(".chat")!.style.width = ""
  click("固定到看板")
  await wait(".reference")
  click("更多")
  await sleep(60)
  click("编辑看板")
  await sleep(100)
  const controls = document.querySelectorAll<HTMLElement>(".scroller .react-resizable-handle-se")
  arrow(controls[controls.length - 1], "ArrowLeft")
  await sleep(300)
  click("保存")
  await sleep(300)
  assert(!get('button[aria-label="撤销"]'), "布局保存失败")
  const edit = performance.now()
  await input("给这张图加一个均线开关")
  for (let i = 0; i < 2800; i++) {
    if (get(".proposal > details")) break
    if (i > 60 && !generating()) throw Error("编辑未生成修改 " + get(".chat")!.innerText.slice(-180))
    await sleep(55)
  }
  await wait(".proposal > details")
  status("Codex patch ms=" + Math.round(performance.now() - edit))
  click("应用修改")
  await sleep(350)
  assert(get(".scroller")!.innerText.includes("均线"), "均线未保存")
  click("更多")
  await sleep(80)
  click("撤销上次更改")
  await sleep(300)
  assert(!get(".scroller")!.innerText.includes("均线"), "修改撤销失败")
  click("应用修改")
  await sleep(350)
  const program = (await invoke<Snapshot>("load_workspace")).document.boards[0].program.openUI
  assert(program.includes("均线"), "重新应用后均线未保存")
  sessionStorage.setItem("reload-check", program)
  location.reload()
}
async function realSec() {
  await verifyProvider()
  await wait(".agent textarea")
  const starters = await wait(".openui-agent-composer-slot .openui-agent-conversation-starter")
  assert(starters.getBoundingClientRect().height > 0, "侧栏快捷提问未显示")
  const prompt = Array.from(starters.querySelectorAll("button")).find((b) =>
    b.innerText.includes("对比 MU 与 NVDA"),
  )
  assert(prompt, "未显示 SEC 快捷提问")
  prompt.click()
  let analyzed = false
  for (let i = 0; i < 2500; i++) {
    if (get(".agent")?.textContent?.includes("SEC 财报")) analyzed = true
    if (get(".proposal " + sourceButton)) break
    if (get(".proposal .notice") || (i > 40 && !generating() && !get(".proposal")))
      throw Error(get(".chat")!.innerText.slice(-200))
    await sleep(55)
  }
  const result = await inspectSource(".proposal", "SEC EDGAR")
  assert(analyzed && result.text.includes("MU_end"), "模型没有返回真实 SEC 数据绑定")
  status("PASS SEC chat and preview " + result.count)
}
async function checkStock(scope: string, days: number) {
  const result = await inspectSource(scope, "Yahoo Finance")
  assert(result.request.includes("NFLX") && result.count === days, "NFLX 周期或代码错误 " + result.request)
}
async function realStock() {
  if (sessionStorage.getItem("stock-check")) {
    await checkStock(newTile, 20)
    await openConnections()
    const current = await listTools()
    await setSource(current.epoch, "yahoo", false)
    const afterDisable = await listTools()
    await setSource(afterDisable.epoch, "stooq", false)
    await sleep(150)
    await returnToBoard()
    const blocked = await wait(".tile .notice")
    assert(blocked.innerText.includes("停用"), "停用数据源后未提示已停用")
    const updated = await listTools()
    assert(!updated.tools.some((t) => t.name === "price_history"), "停用后仍暴露行情工具")
    assert(!get(".tile " + cardView), "撤权后仍展示公开数据")
    sessionStorage.removeItem("stock-check")
    status("PASS NFLX agent read, shared dashboard data, period switch, pin, reload and revoke")
    return
  }
  await verifyProvider()
  let analyzed = false
  const stages = new MutationObserver(() => {
    if (get(".agent")?.textContent?.includes("日线行情")) analyzed = true
  })
  stages.observe(get(".chat")!, { childList: true, characterData: true, subtree: true })
  const question =
    import.meta.env.VITE_REAL_STOCK === "typo"
      ? "帮我展示下netlflex否去股价的走势"
      : "帮我展示下netlflex过去股价的走势"
  await input(question)
  for (let i = 0; i < 1800; i++) {
    if (get(".proposal " + sourceButton)) break
    if (get(".proposal .notice") || (i > 25 && !generating() && !get(".proposal")))
      throw Error(get(".chat")!.innerText.slice(-180))
    await sleep(70)
  }
  await checkStock(".proposal", 60)
  stages.disconnect()
  assert(analyzed, "模型未先读取工具结果")
  const panel = get(".proposal")!
  assert(get("svg, canvas", get(".surface", panel)!) || get('[role="img"]', panel), "未显示图表")
  status("NFLX 60 trading days via OpenUI sources")
  const toggle = Array.from(panel.querySelectorAll<HTMLElement>('button,[role="radio"]')).find((el) =>
    /^(近\s*)?20/.test(el.innerText.trim()),
  )
  assert(toggle, "未找到 20 日周期")
  toggle.click()
  await checkStock(".proposal", 20)
  assert(!generating(), "切换周期不应重新调用模型")
  get('[aria-label="放大"]', panel)!.click()
  await checkStock(".openui-detailed-view-panel", 20)
  click("Close detailed-view panel")
  await sleep(450)
  await checkStock(".agent .proposal", 20)
  click("Open sidebar")
  await sleep(400)
  click("图表与看板")
  const artifact = await wait(".openui-agent-artifact-browser__item", 200)
  artifact.click()
  await checkStock(".openui-agent-artifact-view", 20)
  status("official detailed view and artifact browser kept the same period")
  click("固定到看板")
  await checkStock(newTile, 20)
  sessionStorage.setItem("stock-check", "1")
  location.reload()
}

function fill(el: HTMLInputElement, value: string) {
  Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(el, value)
  el.dispatchEvent(new Event("input", { bubbles: true }))
  el.dispatchEvent(new Event("change", { bubbles: true }))
}
async function returnToBoard() {
  get(".board-links .nav-link")!.click()
  await wait(".board-page .dashboard-title")
}
async function openSettingsSection(id: string) {
  const details = (await wait(`.settings-page details[data-settings-section="${id}"]`)) as HTMLDetailsElement
  if (!details.open) {
    details.querySelector<HTMLElement>(":scope > summary")?.click()
    await sleep(80)
  }
}
async function openConnections() {
  await inArea(".nav", "基础设置")
  await openSettingsSection("sources")
  await wait(".settings-page .connections")
}
async function setFilingDate(date: string) {
  await inArea(".nav", "基础设置")
  await openSettingsSection("sources")
  const field = (await wait(".settings-page input[type=date]")) as HTMLInputElement
  if (date) fill(field, date)
  else await inArea(".settings-page", "最新")
  await sleep(150)
  assert(field.value === (date || new Date().toISOString().slice(0, 10)), "财报日期设置不正确")
  await returnToBoard()
}
async function verifyPublicBoard() {
  const catalog = await listTools()
  assert(catalog.tools.length === 4 && catalog.tools.every((t) => t.external), "发现非公开数据源")
  assert(
    !document.querySelector("option[value^=demo]") &&
      !document.body.innerText.match(/模拟|示例|演示|样本|预算试算/),
    "残留示例数据",
  )
  status("checking market data source")
  const prices = await inspectSource("[data-card=marketCard]", "Yahoo Finance")
  assert(prices.text.includes("SPY") && prices.text.includes("MU"), "官方来源未显示行情数据")
  status("checking SEC source and period selector")
  const reports = await inspectSource("[data-card=marginCard]", "SEC EDGAR")
  assert(
    reports.count === 4 && reports.text.includes("MU_end") && reports.text.includes("NVDA_end"),
    "缺少两家公司实际期末",
  )
  const eight = Array.from(
    document.querySelectorAll<HTMLElement>(".dashboard button,.dashboard [role=radio]"),
  ).find((el) => el.innerText.includes("八季"))
  assert(eight, "无法切换 SEC 季数")
  eight.click()
  await sleep(500)
  assert((await inspectSource("[data-card=marginCard]", "SEC EDGAR")).count === 8, "八季度图渲染失败")
  await setFilingDate("2026-10-10")
  await sleep(300)
  status("checking historical SEC cutoff")
  const historic = await inspectSource("[data-card=marginCard]", "SEC EDGAR")
  const facts = await query(
    { name: "reports", arguments: { connection: "sec", quarters: "4" } },
    "2026-10-10",
    catalog.epoch,
  )
  assert(facts.asOf === "2026-10-09" && facts.periodEnds?.MU && facts.periodEnds.NVDA, "历史披露日错误")
  assert(
    historic.text.includes(facts.periodEnds.MU) &&
      historic.text.includes(facts.periodEnds.NVDA) &&
      !historic.text.includes("2026-12"),
    "历史日期读到后续披露",
  )
  // SEC's public feed has no reports this early. Exercise the SDK error and
  // retry slots without faking a query or replacing the other live card.
  await setFilingDate("1990-01-01")
  const missing = await wait('.scroller .surface [role="alert"]', 400)
  assert(
    missing.innerText.includes("所选日期前没有可核对的 SEC 季报"),
    "未展示真实缺报原因 " + missing.innerText,
  )
  assert(!get("[data-card=marginCard] " + cardView), "无财报时残留读数")
  await renderedCard("[data-card=marketCard]")
  click("Try again")
  for (let n = 0; n < 100 && missing.isConnected; n++) await sleep(30)
  assert(!missing.isConnected, "未发起重试")
  await wait('.scroller .surface [role="alert"]', 400)
  await setFilingDate("")
  await sleep(300)
  await renderedCard("[data-card=marginCard]")
  assert(!get('.scroller .surface [role="alert"]'), "恢复最新后仍显示缺报")
  await renderedCard("[data-card=marketCard]")
  assert(document.querySelectorAll(".scroller .tile").length === 2, "来源检查不应改动看板")
  status("SEC cutoff, latest, 4/8 quarters and Yahoo passed")
}

function arrow(target: HTMLElement, key: string) {
  target.focus()
  target.dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true }))
}

// Exercise the actual WKWebView cascade, including React Grid Layout's
// packaged defaults. Transparent hit targets must also stay outside the tile.
function checkHandles(panel: HTMLElement, tile: HTMLElement) {
  const frame = panel.getBoundingClientRect()
  const body = tile.getBoundingClientRect()
  for (const direction of ["n", "ne", "e", "se", "s", "sw", "w", "nw"]) {
    const handle = get(".react-resizable-handle-" + direction, panel)
    assert(handle && getComputedStyle(handle).transform === "none", "缩放手柄缺失或旋转 " + direction)
    const r = handle.getBoundingClientRect()
    const x = direction.includes("w")
      ? frame.left
      : direction.includes("e")
        ? frame.right
        : frame.left + frame.width / 2
    const y = direction.includes("n")
      ? frame.top
      : direction.includes("s")
        ? frame.bottom
        : frame.top + frame.height / 2
    assert(
      Math.abs(r.left + r.width / 2 - x) <= 1.5 && Math.abs(r.top + r.height / 2 - y) <= 1.5,
      "缩放手柄偏离边框 " + direction,
    )
    assert(
      r.right <= body.left || r.left >= body.right || r.bottom <= body.top || r.top >= body.bottom,
      "缩放热区侵入卡片内容 " + direction,
    )
    const mark = getComputedStyle(handle, "::after")
    assert(
      parseFloat(mark.width) <= r.width && parseFloat(mark.height) <= r.height,
      "缩放标记越界 " + direction,
    )
  }
}

function checkBoardHeader() {
  const header = get(".board-page .dashboard-title")!
  assert(header?.children.length === 1 && get("h1", header), "看板标题应当只有一行")
  assert(
    !get(".board-page :is(.tools,.board-description,input[type=date],.surface-heading button[aria-pressed])"),
    "看板仍显示说明、筛选日期或全局来源栏",
  )
  assert(!get(".board-page .surface-heading:empty"), "看板残留空白工具栏")
}
async function arrangement(checked: boolean) {
  const item = await wait('.dashboard-title [role="switch"]')
  checkBoardHeader()
  const label = get(".auto-arrange label")!
  assert(
    label?.innerText === "自动排列" &&
      label.getAttribute("for") === item.id &&
      item.getAttribute("aria-checked") === String(checked),
    "自动排列开关状态错误，应为 " + checked,
  )
  const row = item.closest(".dashboard-title")!
  const box = item.getBoundingClientRect()
  const caption = label.getBoundingClientRect()
  assert(
    box.width > 0 &&
      box.height > 0 &&
      caption.width > 0 &&
      row.scrollWidth <= row.clientWidth + 1 &&
      Math.abs(caption.top + caption.height / 2 - box.top - box.height / 2) < 5,
    "标题栏开关显示不完整 " + [box.width, box.height, caption.width, row.scrollWidth, row.clientWidth],
  )
  assert(
    !get('.dashboard-title [aria-label="添加组件"]') && !get(".dashboard-title .lucide-plus"),
    "标题栏残留模板加号",
  )
  return item
}
function checkBrowseActions() {
  checkBoardHeader()
  const title = get(".dashboard-title")!
  assert(!get("h1 button, h1 input", title), "浏览时看板名称仍可编辑")
  assert(!get('[role="switch"]', title) && !title.innerText.includes("自动排列"), "浏览时仍显示自动排列")
  assert(!get('[aria-label="添加组件"],.lucide-plus', title), "浏览时残留预设加号")
}
async function boardMenu() {
  checkBrowseActions()
  click("更多")
  const menu = await wait(".menu")
  assert(get("[role=menuitem]", menu)?.textContent?.includes("编辑看板"), "编辑看板不是首项")
  assert(!menu.innerText.includes("重命名"), "浏览菜单仍允许直接改名")
  assert(!/看板外观|主题色/.test(menu.innerText), "看板菜单仍显示外观选项")
  assert(
    !menu.innerText.includes("自动排列") && !get('[role="menuitemcheckbox"]', menu),
    "自动排列仍藏在菜单里",
  )
}

async function editBoardTitle(value: string, finish: "Enter" | "Escape" | "blur" = "Enter") {
  const button = await wait(".dashboard-title h1 button")
  button.click()
  const field = (await wait(".board-name")) as HTMLInputElement
  fill(field, value)
  await sleep(100)
  if (finish === "blur") field.blur()
  else field.dispatchEvent(new KeyboardEvent("keydown", { key: finish, bubbles: true }))
  return (await wait(".dashboard-title h1 button")).innerText
}

async function cardTools() {
  status("checking public card sources " + document.visibilityState + " " + get(".board-grid")?.clientWidth)
  const a = "marketCard",
    b = pricesOnly
      ? (await wait(".scroller [data-card]:not([data-card=marketCard])")).dataset.card!
      : "marginCard"
  const panel = (id: string) => get(".scroller [data-panel=" + id + "]")!
  const tile = (id: string) => get(".scroller [data-card=" + id + "]")!
  const grid = () => get(".scroller .board-grid")!
  const corner = (id: string) => get(".react-resizable-handle-se", panel(id))!
  const grip = (id: string) => get(".grip", tile(id))!
  const tool = (id: string, label: string) => get('[aria-label="' + label + '"]', tile(id))!
  const column = () => (grid().clientWidth + 12) / 24
  const ready = async () => {
    await renderedCard("[data-card=marketCard]")
    await renderedCard("[data-card=" + b + "]")
    await sleep(350)
  }
  const check = (id: string, x: number, y: number, w: number, h: number) => {
    if (grid().hasAttribute("data-editing")) checkHandles(panel(id), tile(id))
    const bounds = panel(id).getBoundingClientRect()
    const origin = grid().getBoundingClientRect()
    const actual = [bounds.left - origin.left, bounds.top - origin.top, bounds.width, bounds.height]
    const expected = [column() * x, y * 24, column() * w - 12, h * 24 - 12]
    assert(
      actual.every((v, i) => Math.abs(v - expected[i]) < 1.5),
      id +
        " 位置或大小错误 " +
        actual.join() +
        " 期望 " +
        expected.join() +
        " " +
        document.visibilityState +
        " " +
        get(".scroller")?.clientWidth +
        " / " +
        grid().clientWidth +
        " " +
        panel(id).style.cssText,
    )
    return bounds
  }
  async function drag(node: HTMLElement, dx: number, dy: number, cancel = false) {
    assert(node, "拖动目标不存在")
    const activePanel = node.closest<HTMLElement>("[data-panel]")!
    const target = activePanel.dataset.panel
    const other = target === a ? b : a
    const peerCard = get(".openui-dashboard-card", tile(other))!
    const peerPanel = panel(other).getBoundingClientRect()
    const beforePeer = peerCard.getBoundingClientRect()
    node.scrollIntoView({ block: "nearest", inline: "nearest", behavior: "instant" })
    const r = node.getBoundingClientRect()
    const x = Math.round(r.left + r.width / 2),
      y = Math.round(r.top + r.height / 2)
    const hit = document.elementFromPoint(x, y)
    assert(hit && node.contains(hit), "手柄被遮挡 " + node.className + " by " + hit?.className + " " + [x, y])
    function dispatch(target: EventTarget, type: string, left: number, top: number) {
      target.dispatchEvent(
        new MouseEvent(type, {
          view: window,
          bubbles: true,
          cancelable: true,
          button: 0,
          buttons: type === "mouseup" ? 0 : 1,
          clientX: Math.round(x + left),
          clientY: Math.round(y + top),
        }),
      )
    }
    // Wait for the grid to commit each pointer move before sending the next.
    // On a busy WebView a fixed delay can release a resize on an earlier frame.
    async function move(left: number, top: number) {
      const before = activePanel.getBoundingClientRect()
      dispatch(document, "mousemove", left, top)
      for (let frame = 0; frame < 100; frame++) {
        await sleep(25)
        assert(activePanel.isConnected, "拖动期间面板被卸载 " + node.className)
        const rect = activePanel.getBoundingClientRect()
        if (
          grid().dataset.active &&
          get(".react-grid-placeholder") &&
          (rect.x !== before.x ||
            rect.y !== before.y ||
            rect.width !== before.width ||
            rect.height !== before.height)
        )
          return
      }
      throw Error("没有实时拖动预览 " + node.className + " " + activePanel.style.cssText)
    }
    // WKWebView may also send hover events unrelated to this synthetic drag.
    let hoverMoves = 0
    function ignoreHover(e: MouseEvent) {
      if (e.isTrusted && e.buttons === 0) {
        hoverMoves++
        e.stopPropagation()
      }
    }
    window.addEventListener("mousemove", ignoreHover, true)
    try {
      dispatch(node, "mousedown", 0, 0)
      await wait(".grid-panel:is(.resizing, .react-draggable-dragging)")
      await move(dx / 2, dy / 2)
      await move(dx, dy)
      if (cancel) {
        window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true }))
        await wait(".board-grid:not([data-active])")
      }
      dispatch(document, "mouseup", dx, dy)
    } finally {
      window.removeEventListener("mousemove", ignoreHover, true)
    }
    await ready()
    assert(!grid().dataset.active && !get(".react-grid-placeholder"), "未清除拖动预览")
    const afterPeer = get(".openui-dashboard-card", tile(other))!.getBoundingClientRect()
    const afterBox = panel(other).getBoundingClientRect()
    assert(
      beforePeer.width === afterPeer.width &&
        beforePeer.height === afterPeer.height &&
        peerPanel.width === afterBox.width &&
        peerPanel.height === afterBox.height,
      other +
        " 邻卡尺寸改变 " +
        [beforePeer.width, beforePeer.height] +
        " → " +
        [afterPeer.width, afterPeer.height] +
        " grid=" +
        grid().clientWidth +
        " " +
        node.className,
    )
    if (!cancel) assert(peerCard.isConnected, "改尺寸导致邻卡重新挂载")
    status(
      "drag " +
        target +
        " · " +
        Math.round(afterBox.width) +
        " × " +
        Math.round(afterBox.height) +
        " peer intact, unrelated hover moves " +
        hoverMoves,
    )
  }
  async function toggleArrangement(checked: boolean) {
    const item = await arrangement(checked)
    item.click()
    await ready()
  }
  await ready()
  status("board ready " + grid().clientWidth)
  if (sessionStorage.getItem("card-reload")) {
    check(a, 0, 0, 10, 12)
    check(b, 12, 0, 12, 15)
    assert(tile(a).innerText.includes("股价比较"), "重开后丢失标题")
    assert(!corner(a) && !grip(a), "浏览状态仍有手柄")
    status("window compact")
    await wait(".assistant-launch")
    await sleep(450)
    assert(!grid().dataset.stacked && grid().clientWidth >= 624, "最小窗口看板宽度不足 " + grid().clientWidth)
    status("window desktop")
    for (let i = 0; i < 60 && window.innerWidth !== 1320; i++) await sleep(50)
    await sleep(450)
    check(a, 0, 0, 10, 12)
    check(b, 12, 0, 12, 15)
    const saved = await invoke<Snapshot>("load_workspace")
    assert(
      saved.document.boards[0].autoArrange === false && saved.document.boards[1].autoArrange !== false,
      "重开后未按看板保留开关",
    )
    await boardMenu()
    click("编辑看板")
    await wait(".tile-tools.editing")
    await toggleArrangement(false)
    assert((await invoke<Snapshot>("load_workspace")).revision === saved.revision, "切换自动排列提前写入")
    click("保存")
    await wait(".tile-tools:not(.editing)")
    const compacted = await invoke<Snapshot>("load_workspace")
    assert(
      compacted.document.boards[0].autoArrange === true && compacted.revision === saved.revision + 1,
      "开关未随草稿保存",
    )
    await boardMenu()
    click("撤销上次更改")
    await ready()
    assert(
      (await invoke<Snapshot>("load_workspace")).document.boards[0].autoArrange === false,
      "未能撤销自动排列",
    )
    sessionStorage.removeItem("card-reload")
    status(
      "PASS auto arrange, free gaps, per-board toggle, independent sizes and positions, drag, collision, Escape, keyboard, undo, edit, save, reload and narrow view",
    )
    return
  }
  const revision = async () => (await invoke<Snapshot>("load_workspace")).revision
  const before = await revision()
  checkBrowseActions()
  const gap = grid().getBoundingClientRect().top - get(".dashboard-title")!.getBoundingClientRect().bottom
  assert(gap >= -1 && gap < 40, "看板顶部残留空白 " + gap)
  const chart = await renderedCard("[data-card=marketCard]")
  assert(get(".openui-dashboard-card-subtitle", chart)?.innerText.includes("SPY"), "原生副标题丢失")
  assert(
    Math.abs(chart.getBoundingClientRect().height - tile(a).getBoundingClientRect().height) < 1,
    "已移除的卡片脚注仍占位",
  )
  const expand = tool(a, "放大")
  expand.focus()
  const bar = expand.closest<HTMLElement>(".tile-tools")!
  assert(
    getComputedStyle(bar).opacity === "1" && getComputedStyle(bar).pointerEvents !== "none",
    "键盘聚焦后无法使用卡片操作",
  )
  await inspectDetail("[data-card=marketCard]")
  if (pricesOnly) {
    const tabs = document.querySelectorAll<HTMLElement>(".board-links .nav-link")
    tabs[1].click()
    const caption = await wait(".tile .openui-intelligent-caption", 600)
    assert(caption.innerText === "USD", "固定时丢失了 OpenUI 原有的币种说明")
    await checkStock(".scroller .tile", 60)
    tabs[0].click()
    await ready()
  }
  status(
    "compact header, native card and expanded inspection verified" +
      (pricesOnly ? ", pinned Intelligent UI caption and NFLX data preserved" : ""),
  )
  await boardMenu()
  click("编辑看板")
  await wait(".tile-tools.editing")
  await arrangement(true)
  assert(!get('.dashboard-title [aria-label="更多"]'), "编辑时残留空菜单")
  await ready()
  check(a, 0, 0, 24, 15)
  check(b, 0, 15, 24, 15)
  assert(!get(".tile-tools [role=combobox]"), "仍有尺寸参数菜单")
  // Reproduce the compact, three-source KPI card in an isolated draft.
  tool(a, "编辑组件").click()
  const editor = await wait(".editor textarea")
  const symbols = ["SPY", "ONEQ", "DIA"]
  const program = [
    "root = Dashboard([section])",
    'section = Section("", [summary])',
    "summary = Panel(marketCard,0,0,18,8)",
    "marketCard = Kpis([" +
      symbols
        .map(
          (s, i) =>
            'Kpi("' + s + '",q' + i + '.quote.close,"number",null,null,null,Trend(q' + i + ".rows.close))",
        )
        .join(",") +
      "])",
    ...symbols.map(
      (s, i) =>
        "q" + i + ' = Query("price_history",{connection:"yahoo",symbol:"' + s + '",days:10},{rows:[]})',
    ),
  ].join("\n")
  Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")!.set!.call(editor, program)
  editor.dispatchEvent(new Event("input", { bubbles: true }))
  await sleep(200)
  await inArea(".host-dialog", "应用到草稿")
  await renderedCard("[data-card=marketCard]")
  await wait("[data-card=marketCard] .openui-dashboard-kpis")
  grip(a).focus()
  await sleep(180)
  check(a, 0, 0, 18, 8)
  assert(
    symbols.every((symbol) => tile(a).innerText.includes(symbol)),
    "未展示全部三个指数",
  )
  assert(!tile(a).innerText.includes("Yahoo Finance"), "三个查询不应产生来源脚注")
  for (const node of [grip(a), tool(a, "编辑组件"), tool(a, "移除")]) {
    node.scrollIntoView({ block: "nearest", behavior: "instant" })
    const r = node.getBoundingClientRect()
    for (const x of [r.left + 2, r.right - 2])
      assert(
        node.contains(document.elementFromPoint(x, r.top + r.height / 2)),
        "工具被遮挡 " + node.className,
      )
  }
  status("KPI toolbar and eight handles clear, no source footers")
  click("撤销")
  await ready()
  status("single full-width card · " + grid().clientWidth + "px")
  await drag(corner(a), -column() * 14, -72, true)
  check(a, 0, 0, 24, 15)
  await drag(corner(a), -column() * 14, -72)
  check(a, 0, 0, 10, 12)
  check(b, 0, 12, 24, 15)
  click("撤销")
  await ready()
  check(b, 0, 15, 24, 15)
  await toggleArrangement(true)
  await drag(corner(a), -column() * 14, -72)
  check(a, 0, 0, 10, 12)
  check(b, 0, 15, 24, 15)
  await toggleArrangement(false)
  check(a, 0, 0, 10, 12)
  check(b, 0, 12, 24, 15)
  click("撤销")
  await ready()
  check(b, 0, 15, 24, 15)
  status("vertical compaction, free gap and toggle undo passed, checking side-by-side cards")
  await drag(get(".react-resizable-handle-w", panel(b))!, column() * 12, 0)
  check(a, 0, 0, 10, 12)
  check(b, 12, 15, 12, 15)
  await drag(get(".openui-dashboard-card-title", tile(b))!, 0, -15 * 24)
  check(a, 0, 0, 10, 12)
  check(b, 12, 0, 12, 15)
  status("edge resize, neighbor unchanged")
  await drag(get(".react-resizable-handle-s", panel(a))!, 0, 96)
  check(a, 0, 0, 10, 16)
  check(b, 12, 0, 12, 15)
  click("撤销")
  await ready()
  check(a, 0, 0, 10, 12)
  await drag(get(".react-resizable-handle-e", panel(a))!, column() * 4, 0)
  check(a, 0, 0, 14, 12)
  check(b, 12, 12, 12, 15)
  click("撤销")
  await ready()
  check(b, 12, 0, 12, 15)
  status("keyboard, undo, title and removal")
  arrow(corner(a), "ArrowRight")
  await ready()
  check(a, 0, 0, 11, 12)
  assert(document.activeElement === corner(a), "缩放后失去键盘焦点")
  arrow(corner(a), "ArrowLeft")
  await ready()
  arrow(grip(a), "ArrowRight")
  await ready()
  check(a, 1, 0, 10, 12)
  assert(document.activeElement === grip(a), "移动后失去键盘焦点")
  arrow(grip(a), "ArrowLeft")
  await ready()
  tool(a, "编辑组件").click()
  fill((await wait(".editor input")) as HTMLInputElement, "股价比较")
  await sleep(220)
  await inArea(".host-dialog", "应用到草稿")
  await ready()
  tool(a, "移除").click()
  await sleep(350)
  assert(!tile(a), "移除未生效")
  check(b, 12, 0, 12, 15)
  click("撤销")
  await ready()
  assert(tile(a).innerText.includes("股价比较"), "撤销未恢复标题")
  assert((await revision()) === before, "提前保存了草稿")
  click("保存")
  await wait(".tile-tools:not(.editing)")
  checkBrowseActions()
  assert((await revision()) === before + 1, "草稿未一次保存")
  sessionStorage.setItem("card-reload", "1")
  location.reload()
}
async function inspectDetail(tile: string) {
  get('[aria-label="放大"]', get(tile)!)!.click()
  const inspect = await wait(".big-chart .surface-heading button[aria-pressed]")
  await renderedCard(".big-chart")
  inspect.click()
  const target = await wait(".big-chart [data-openui-bound]")
  target.click()
  const popup = await wait("[data-openui-sources-popover]")
  assert(
    popup.textContent?.includes("prices") || popup.textContent?.includes("Yahoo"),
    "没有关联到查询 " + popup.innerText.slice(0, 100),
  )
  inspect.click()
  await sleep(250)
  await inArea(".host-dialog", "关闭")
}
async function inspectAndAsk() {
  const snapshot = async () => (await invoke<Snapshot>("load_workspace")).document.boards[0].program.openUI
  const original = await snapshot()
  const tile = '[data-card="marketCard"]'
  await renderedCard(tile)
  await inspectDetail(tile)
  const days = [...get(tile)!.querySelectorAll<HTMLElement>('button,[role="radio"]')].find((el) =>
    el.textContent?.includes("近 5 日"),
  )
  assert(days, "找不到周期")
  days.click()
  assert((await inspectSource(tile, "Yahoo Finance")).count === 5, "筛选后应返回 5 个交易日")
  get('[aria-label="引用并追问"]', get(tile)!)!.click()
  await wait(".reference")
  await input("我当前屏幕上选中了近几个交易日？只回答阿拉伯数字，无需改图。")
  await wait('.agent button[aria-label="Cancel message"]')
  for (let i = 0; i < 2400 && generating(); i++) await sleep(60)
  const answer = get(".agent .openui-markdown-renderer")?.textContent ?? ""
  assert(
    answer.trim().startsWith("5"),
    "追问忽略了当前筛选 " + answer + " " + get(".agent")!.innerText.slice(-118),
  )
  assert((await snapshot()) === original, "临时筛选或追问改写看板")
  await inArea(".chat", "新对话")
  await sleep(350)
  assert(!get(".reference"), "新对话仍带有上张卡引用")
  click("更多")
  await sleep(100)
  click("编辑看板")
  await sleep(250)
  click("保存当前筛选到草稿")
  await sleep(300)
  assert((await snapshot()) === original, "草稿提前提交")
  click("保存")
  await sleep(450)
  assert((await snapshot()).includes('$days = "5"'), "筛选未保存")
  status("PASS native inspect, filter-aware follow-up, new thread, draft and explicit save")
}
async function tableFlow() {
  await wait(".agent textarea")
  const url = "https://api.frankfurter.dev/v2/rates"
  await input("请接入这个公开 JSON 表，连接名称用 Frankfurter，根层就是数组，地址是 " + url)
  for (let i = 0; i < 2400; i++) {
    if (get(".proposal .pin")) break
    if (i > 50 && !generating()) throw Error(get(".chat")!.innerText.slice(-210))
    await sleep(50)
  }
  assert((await listTools()).tools.length === 4, "确认前发生接入")
  click("核对并接入数据源")
  const address = await wait("input[name=url]")
  assert((address as HTMLInputElement).value === url, "连接地址不一致")
  status("approved public data source proposal")
  click("验证并接入")
  for (let i = 0; i < 2200 && !get(".connections section:nth-of-type(3)"); i++) {
    if (get(".connections .notice")) throw Error(get(".connections .notice")!.innerText)
    await sleep(50)
  }
  const cat = await listTools()
  const table = cat.tools.find((t) => t.name.startsWith("json_"))
  assert(table, "新连接未注册")
  const connected = cat.available.find((c) => c.id === table.connection)
  assert(connected?.schema, "未找到表结构")
  assert(
    connected.schema.columns.some((c) => c.name === "rate" && c.type === "REAL"),
    "未生成数值列",
  )
  const result = await dashboardInterpreter(cat, "dashboard")(
    "sqlite_query",
    {
      connection: "warehouse",
      sql: `SELECT quote, rate FROM "${table.connection}" ORDER BY _position LIMIT 3`,
    },
    "",
  )
  assert(result.provider === "Frankfurter", "SQL 未标明实际来源")
  assert(result.rows.length === 3 && typeof result.rows[0].rate === "number", "仓库查询失败")
  status("registered " + connected.schema.primaryKey.join("+") + ", SQL verified")
  assert(!JSON.stringify(table).includes("frankfurter.dev"), "工具泄露地址")
  click("完成")
  await sleep(300)
  await input(
    "先用 sqlite_tables 核对已连接的 Frankfurter 公开表，再用 sqlite_query 查询前 10 个报价币种的真实汇率。生成一个直接绑定 sqlite_query 的柱状图，横轴 quote，纵轴 rate。",
  )
  for (let i = 0; i < 2800; i++) {
    if (get(".proposal " + sourceButton)) break
    if (get(".proposal .notice") || (i > 50 && !generating() && !get(".proposal")))
      throw Error(get(".chat")!.innerText.slice(-220))
    await sleep(50)
  }
  await inspectSource(".proposal", "本地数据仓库")
  click("固定到看板")
  await wait(".reference")
  const info = await inspectSource(newTile, "本地数据仓库")
  assert(info.count === 10 && info.request.includes(table.connection), "未绑定真实的 SQL 表")
  assert(info.text.includes("quote") && info.text.includes("rate"), "未找到原始列")
  status("table verified " + info.count)
  await openConnections()
  const row = get(".connections section:nth-of-type(3)")!
  const toggleBtn = [...row.querySelectorAll("button")].find((b) =>
    ["停用", "启用"].includes(b.textContent?.trim() ?? ""),
  )!
  toggleBtn.click()
  // Wait for the UI to consume the updated catalog, not just the Rust commit.
  for (let n = 0; n < 160 && !row.innerText.includes("启用"); n++) await sleep(50)
  assert(row.innerText.includes("启用"), "未在界面停用数据源")
  await sleep(100)
  await returnToBoard()
  const denied = await wait('.scroller .surface [role="alert"]', 400)
  const remaining = await listTools()
  assert(
    !remaining.tools.find((t) => t.name === table.name) && remaining.tools.length === 4,
    "授权未按连接隔离",
  )
  assert(!get(".proposal"), "授权改变后仍保留模型结果")
  await renderedCard("[data-card=marketCard]")
  assert(
    denied.innerText.includes("停用") && !get(newTile + " " + cardView),
    "停用的表没有保留显式状态 " + denied.innerText,
  )
  status("PASS public JSON registration, discovery, real assistant, pin, inspect, revoke only one connection")
}
async function sharedDraft() {
  await wait(".agent textarea")
  const snapshot = () => invoke<Snapshot>("load_workspace")
  const start = await snapshot()
  click("更多")
  await sleep(120)
  click("编辑看板")
  arrow(await wait("[data-panel=marginCard] .react-resizable-handle-se"), "ArrowLeft")
  await sleep(350)
  const margin = () => get(".scroller [data-panel=marginCard]")!.getBoundingClientRect()
  const market = () => get(".scroller [data-panel=marketCard]")!.getBoundingClientRect()
  const draftWidth = margin().width
  assert(draftWidth < market().width, "手动修改宽度未生效")
  await input(
    "把当前草稿里的两张卡放在同一行，保持先后顺序，左边第一张占三分之一，右边第二张占三分之二，第一张高 16 格，第二张高 13 格。保留卡片的标识、标题、数据和筛选。",
  )
  for (let i = 0; i < 2700; i++) {
    if (get(".proposal > details")) break
    if (i > 60 && !generating()) throw Error("修改草稿 " + get(".chat")!.innerText.slice(-205))
    await sleep(60)
  }
  click("应用修改")
  await sleep(300)
  assert((await snapshot()).revision === start.revision, "AI 提前提交了草稿")
  assert(
    Math.abs(margin().width + 12 - (market().width + 12) * 2) < 3 && market().top === margin().top,
    "没有应用 AI 的并排尺寸",
  )
  assert(market().height === 16 * 24 - 12 && margin().height === 13 * 24 - 12, "AI 修改时没有独立高度")
  click("撤销")
  await sleep(350)
  assert(margin().width === draftWidth && margin().top > market().top, "撤销越过手动改动")
  click("应用修改")
  await sleep(230)
  click("保存")
  await sleep(400)
  const saved = await snapshot()
  assert(saved.revision === start.revision + 1, "共享草稿未合并成一个版本")
  await renderedCard("[data-card=marketCard]")
  await renderedCard("[data-card=marginCard]")
  click("更多")
  await sleep(120)
  click("撤销上次更改")
  await sleep(450)
  assert(
    (await snapshot()).document.boards[0].program.openUI === start.document.boards[0].program.openUI,
    "撤销后程序不一致",
  )
  await inArea(".chat", "新对话")
  await sleep(350)
  status("verified draft co-edit and atomic save")
}
async function singleCard() {
  const current = async () => (await invoke<Snapshot>("load_workspace")).document.boards[0]
  const saved = sessionStorage.getItem("single-card")
  if (saved) {
    const after = await current()
    assert(saved === after.program.openUI && !get("[data-card=marketCard]"), "重开后被移除的卡回来了")
    await renderedCard("[data-card=marginCard]")
    click("更多")
    await sleep(130)
    click("撤销上次更改")
    await renderedCard("[data-card=marketCard]")
    assert(document.querySelectorAll(".tile").length === 2, "撤销未恢复两张卡")
    sessionStorage.removeItem("single-card")
    status("PASS same manual and Codex single-card removal, preserved SEC, reload and undo")
    return
  }
  const before = await current()
  assert(!("blocks" in before) && !!before.program, "看板有第二份布局")
  await renderedCard("[data-card=marketCard]")
  await renderedCard("[data-card=marginCard]")
  click("更多")
  await sleep(120)
  click("编辑看板")
  arrow(await wait("[data-panel=marketCard] .react-resizable-handle-se"), "ArrowLeft")
  await sleep(320)
  assert(
    get("[data-panel=marketCard]")!.offsetWidth < get("[data-panel=marginCard]")!.offsetWidth,
    "单卡缩放失败",
  )
  assert(!get(".tile-tools [role=combobox]"), "仍然显示参数菜单")
  click("撤销")
  await sleep(170)
  const remove = await wait("[data-card=marketCard] [aria-label=移除]")
  remove.click()
  await sleep(150)
  assert(!get("[data-card=marketCard]") && get("[data-card=marginCard]"), "手动移除失败")
  click("保存")
  await sleep(350)
  const manual = await current()
  assert(!manual.program.openUI.includes('Query("market"'), "残留无用行情查询")
  click("更多")
  await sleep(140)
  click("撤销上次更改")
  await wait("[data-card=marketCard]")
  await wait(".agent textarea")
  status("manual row, width, delete, undo passed. Asking Codex")
  await input("帮我把看板上的半导体与spy的看板去掉吧")
  for (let i = 0; i < 3000; i++) {
    if (get(".proposal .removed-cards")) break
    if (i > 60 && !generating()) throw Error("单卡移除没有产生确认 " + get(".chat")!.innerText.slice(-245))
    await sleep(50)
  }
  const msg = get(".proposal .removed-cards")!.innerText
  assert(msg.includes("半导体股与 SPY") && !msg.includes("毛利率"), "移除范围错误 " + msg)
  assert((await current()).program.openUI === before.program.openUI, "确认前已写入")
  click("确认移除")
  await sleep(500)
  const ai = await current()
  assert(
    manual.program.openUI === ai.program.openUI,
    "手动结果和 AI 结果不一致 " + ai.program.openUI.slice(0, 130),
  )
  assert(!get("[data-card=marketCard]") && document.querySelectorAll(".tile").length === 1, "确认后仍有空卡")
  sessionStorage.setItem("single-card", ai.program.openUI)
  location.reload()
}
async function switchBoards() {
  await wait(".nav")
  const tabs = [...document.querySelectorAll<HTMLElement>(".board-links .nav-link")]
  assert(tabs.length >= 2, "未找到两张看板")
  for (const tab of [tabs[1], tabs[0]]) {
    tab.click()
    await sleep(150)
    assert(
      document.querySelectorAll(".dashboard-title").length === 1 &&
        document.querySelectorAll(".scroller").length === 1,
      "切换时残留上一张看板",
    )
    checkSelection(tab.textContent!)
    assert(get(".dashboard-title h1")?.textContent === tab.textContent, "标题与当前看板不一致")
  }
}
async function generatedBoard() {
  await switchBoards()
  await wait(".agent textarea")
  await input(
    "新建一张 NFLX 和 SPY 的股价对比看板，用 market 的 symbols 查询真实数据，包含归一化走势和五日均线两个图，共享一个 5、20、60 日筛选。",
  )
  for (let i = 0; i < 2900; i++) {
    if (get(".proposal " + sourceButton)) break
    if (get(".proposal .notice") || (i > 50 && !generating() && !get(".proposal")))
      throw Error(get(".chat")!.innerText.slice(-250))
    await sleep(55)
  }
  const panel = await wait(".proposal .dashboard")
  assert(get(".agent .openui-tool-call-timeline,.agent .openui-behind-the-scenes"), "没有工具时间线")
  assert((await invoke<Snapshot>("load_workspace")).document.boards.length === 2, "未确认前已经改动看板")
  const info = await inspectSource(".proposal", "Yahoo Finance")
  assert(info.text.includes("NFLX") && info.text.includes("SPY"), "对比列表未使用真实代码")
  status("market query " + info.request)
  assert(panel.querySelector("svg,canvas,[role=img]"), "未生成可视化")
  click("创建看板")
  await sleep(350)
  const saved = (await invoke<Snapshot>("load_workspace")).document.boards
  assert(saved.length === 3, "创建失败")
  const { title, id } = saved[2]
  const displayedTitle = () => get(".dashboard-title h1")?.textContent?.trim() ?? ""
  for (let i = 0; i < 120 && displayedTitle() !== title; i++) await sleep(50)
  assert(displayedTitle() === title, "标题不同 " + JSON.stringify([displayedTitle(), title]))
  await renderedCard(".tile")
  status("board created " + title)
  await inArea(".chat", "新对话")
  await sleep(450)
  assert(!get(".proposal"), "对话未分离")
  click("Open sidebar")
  const resume = await wait(".openui-agent-thread-button-title")
  resume.click()
  await wait(".proposal " + sourceButton, 400)
  assert(get(".proposal")?.innerText.includes("打开看板"), "对话未恢复看板关联")
  if (import.meta.env.VITE_MANAGE === "1") {
    await input(
      "请读取并编辑当前看板，仅把第一张 Card 的标题改成「价格和均线」，副标题注明共同交易日起点为 100。保留它的语句名，保留所有图和查询，不改 Section 和其他卡片。",
    )
    for (let i = 0; i < 2900; i++) {
      if (get(".proposal > details")) break
      if (i > 60 && !generating()) throw Error("编辑看板 " + get(".chat")!.innerText.slice(-180))
      await sleep(50)
    }
    click("应用修改")
    await sleep(400)
    await renderedCard(".tile")
    const edited = await wait(".tile .openui-dashboard-card-title")
    assert(edited.innerText.includes("价格和均线"), "首张卡片标题没有应用 " + edited.innerText)
    const doc = (await invoke<Snapshot>("load_workspace")).document
    const program = doc.boards.find((b) => b.id === id)!.program.openUI
    assert(
      program.includes('Card("价格和均线"') &&
        program.includes('Query("market"') &&
        program.includes("FilterBar("),
      "修改后丢失绑定或共享筛选",
    )
    assert(document.querySelectorAll(".scroller .openui-dashboard-card").length >= 2, "另一张卡片丢失")
    status("assistant dashboard edit applied")
  }
  click("更多")
  await sleep(120)
  click("复制看板")
  await sleep(400)
  assert(displayedTitle().includes("副本"), "复制失败")
  await boardMenu()
  click("编辑看板")
  await editBoardTitle("副本管理")
  await inArea(".dashboard-title", "保存")
  await wait('.dashboard-title [aria-label="更多"]')
  assert(displayedTitle() === "副本管理", "改名未保存")
  if (import.meta.env.VITE_MANAGE === "1") {
    await input("我要删除名为「副本管理」的看板，请发起删除确认。")
    for (let i = 0; i < 2600; i++) {
      if (get(".chat")!.innerText.includes("确认删除…")) break
      if (i > 60 && !generating()) throw Error("删除看板 " + get(".chat")!.innerText.slice(-180))
      await sleep(50)
    }
    assert(displayedTitle() === "副本管理", "助手未经确认删除了看板")
    click("确认删除…")
  } else {
    click("更多")
    await sleep(100)
    click("删除看板")
  }
  await wait(".host-dialog")
  get(".host-dialog .actions button:last-child")!.click()
  await sleep(400)
  const savedBoards = async () => (await invoke<Snapshot>("load_workspace")).document.boards
  const afterDelete = await savedBoards()
  assert(
    afterDelete.length === 3 &&
      !afterDelete.some((b) => b.title === "副本管理") &&
      afterDelete.some((b) => b.title === title),
    "删除未生效或误删原看板",
  )
  click("更多")
  await sleep(100)
  click("撤销上次更改")
  await sleep(400)
  click("搜索")
  await sleep(200)
  assert(
    get(".host-dialog")!.innerText.includes("副本管理") &&
      (await savedBoards()).some((b) => b.title === "副本管理"),
    "删除无法撤销",
  )
  status(
    "PASS live dashboard creation, timeline, provenance, thread recovery, duplicate, rename, delete, undo",
  )
}
async function editField(name: string, value: string) {
  const el = await wait('.host-dialog [aria-label="' + name + '"]')
  const proto = el instanceof HTMLTextAreaElement ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype
  Object.getOwnPropertyDescriptor(proto, "value")!.set!.call(el, value)
  el.dispatchEvent(new Event("input", { bubbles: true }))
  await sleep(70)
}
async function inArea(selector: string, label: string) {
  const area = await wait(selector)
  const b = [...area.querySelectorAll("button")].find(
    (el) =>
      el.textContent?.replace(el.querySelector("kbd")?.textContent || "", "").trim() === label ||
      el.getAttribute("aria-label") === label,
  )
  assert(
    b && !b.disabled,
    "未找到可用操作 " +
      label +
      " " +
      area.innerText.slice(0, 90) +
      " " +
      (get("main .notice")?.innerText || ""),
  )
  if (b.getAttribute("role") === "tab") {
    b.dispatchEvent(new MouseEvent("mousedown", { button: 0, bubbles: true }))
  } else b.click()
  await sleep(180)
}
function checkSelection(text: string) {
  const selected = document.querySelectorAll<HTMLElement>('.nav [aria-current="page"]')
  assert(selected.length === 1 && selected[0].getAttribute("aria-label") === text, "导航选中项错误 " + text)
  const other = get(".nav-link:not([aria-current])")!
  assert(
    getComputedStyle(selected[0]).backgroundColor !== getComputedStyle(other).backgroundColor,
    "缺少导航高亮 " + text,
  )
}
async function checkLayout(selector: string) {
  const main = get(".work-page")!
  const el = await wait(selector)
  for (const width of ["", "432px"]) {
    main.style.maxWidth = width
    await sleep(125)
    for (const node of [el, get(".work-title")!, get(".work-scroll")!, get(".nav")!]) {
      assert(
        node.clientWidth > 0 && node.scrollWidth <= node.clientWidth + 1,
        "横向溢出 " + node.className + " " + node.scrollWidth + "/" + node.clientWidth,
      )
    }
  }
  main.style.maxWidth = ""
}
async function verifyWindow() {
  const toolbar = await wait(".window-toolbar")
  const rail = await wait(".nav")
  const main = await wait("main")
  const chat = await wait(".chat")
  const composer = visibleComposer()
  assert(!get(".connection, .data-switch, .openui-model-switcher", chat), "助手仍有模型或数据源设置栏")
  if (composer) {
    const header = await wait(".agent .openui-agent-mobile-header")
    const model = await wait(".openui-agent-mobile-header .assistant-model")
    assert(model.offsetWidth && model.innerText.trim(), "助手没有显示当前模型")
    assert(!get(".openui-agent-mobile-header-new-chat", header)?.offsetWidth, "助手仍有重复的新对话按钮")
    assert(get(".assistant-new-chat", header)?.offsetWidth, "助手缺少新对话按钮")
    assert(!get('[aria-label="新对话"]', rail), "左侧栏不应保留新对话按钮")
    assert(get('[aria-label="Open sidebar"]', header)?.offsetWidth, "助手缺少对话历史入口")
  }
  const sendKey = async (code: string, key: string, option = true) => {
    window.dispatchEvent(
      new KeyboardEvent("keydown", {
        key,
        code,
        metaKey: code !== "Escape",
        altKey: option,
        bubbles: true,
        cancelable: true,
      }),
    )
    await sleep(380)
  }
  const finder = await wait(".workspace-finder")
  const centered = () => {
    const box = finder.getBoundingClientRect()
    assert(Math.abs(box.left + box.width / 2 - window.innerWidth / 2) < 1, "全局搜索没有在窗口中央")
    assert(toolbar.clientHeight >= 40 && toolbar.hasAttribute("data-tauri-drag-region"), "窗口拖动区丢失")
  }
  centered()
  await sleep(250)
  const canvas = main.clientWidth
  const glyph = await wait(".board-links svg")
  const pos = () => [glyph.getBoundingClientRect().left, glyph.getBoundingClientRect().top].join(",")
  const origin = pos()
  assert(Number(rail.offsetWidth) === 56, "左侧图标栏宽度 " + rail.offsetWidth)
  assert(Math.abs(canvas - 929) <= 2, "初始工作区宽度 " + canvas)
  const expectRail = async (width: number, message: string) => {
    for (let n = 0; n < 40 && rail.offsetWidth !== width; n++) await sleep(50)
    assert(
      rail.offsetWidth === width,
      message +
        " " +
        [rail.dataset.expanded, rail.offsetWidth, document.visibilityState, document.hasFocus()],
    )
  }
  const stable = () => {
    assert(main.clientWidth === canvas, "侧栏挤压画布")
    assert(origin === pos(), "展开时看板图标移动")
  }
  await sendKey("KeyS", "ß")
  await expectRail(216, "侧栏快捷键未展开")
  stable()
  await sendKey("Escape", "Escape", false)
  await expectRail(56, "Esc 未收起侧栏")
  rail.dispatchEvent(new PointerEvent("pointerover", { bubbles: true, pointerType: "mouse" }))
  await sleep(450)
  await expectRail(216, "悬停未展开")
  stable()
  rail.dispatchEvent(
    new PointerEvent("pointerout", { bubbles: true, pointerType: "mouse", relatedTarget: main }),
  )
  await sleep(440)
  await expectRail(56, "移出未收起")
  finder.click()
  await wait('input[aria-label="搜索工作区"]')
  await inArea(".host-dialog", "关闭")
  const divider = await wait(".assistant-divider")
  const before = chat.clientWidth
  divider.dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowLeft", bubbles: true }))
  await sleep(150)
  assert(chat.clientWidth === before + 20, "未调整右侧助手宽度")
  await sendKey("KeyI", "ˆ")
  assert(main.clientWidth === window.innerWidth - 56 && chat.closest("[inert]"), "助手隐藏仍占据宽度")
  click("展开助手")
  await sleep(350)
  assert(chat.clientWidth === before + 20, "重新展开丢失宽度")
  divider.dispatchEvent(new MouseEvent("dblclick", { bubbles: true }))
  await sleep(120)
  assert(chat.clientWidth === before, "双击未重置助手宽度")
  await sendKey("KeyN", "˜")
  assert(get(".host-dialog")?.innerText.includes("新建看板"), "未识别新建看板快捷键")
  await inArea(".host-dialog", "取消")
  status("window compact")
  const launch = await wait(".assistant-launch")
  await sleep(400)
  centered()
  assert(
    window.innerWidth === 800 && window.innerHeight === 490,
    "最小窗口尺寸不符 " + [window.innerWidth, window.innerHeight],
  )
  assert(
    rail.scrollHeight <= rail.clientHeight && main.scrollWidth <= main.clientWidth + 1,
    "最小窗口导航或内容溢出",
  )
  const narrow = main.clientWidth
  await boardMenu()
  click("编辑看板")
  await wait('.dashboard-title [aria-label="撤销"]')
  await arrangement(true)
  await inArea(".dashboard-title", "取消")
  checkBrowseActions()
  assert(narrow === 744 && chat.closest("[inert]"), "窄窗口仍挤占内容")
  launch.click()
  await wait(".assistant-shade")
  await sleep(300)
  assert(main.clientWidth === narrow && main.inert && chat.clientWidth === 360, "窄窗口助手浮层错误")
  if (composer) {
    assert(document.activeElement === visibleComposer(), "助手没有聚焦可见输入框")
    assert(composer.isConnected, "助手浮层重建了对话")
  }
  await sendKey("Escape", "Escape", false)
  assert(!main.inert && !get(".assistant-shade"), "浮层未关闭")
  await inArea(".nav", "研究方法")
  const search = await wait(".method-search")
  const title = await wait(".work-title h1")
  assert(
    Math.abs(search.getBoundingClientRect().top - title.getBoundingClientRect().top) < 8,
    "窄窗口页内搜索换行",
  )
  status("window desktop")
  for (let i = 0; i < 60 && Number(window.innerWidth) !== 1320; i++) await sleep(50)
  await sleep(400)
  assert(!chat.closest("[inert]") && main.clientWidth === canvas, "宽窗口助手未恢复")
  if (composer) assert(composer === visibleComposer(), "切换窗口宽度重建了对话")
  get(".board-links .nav-link")!.click()
  await sleep(240)
  status("window toolbar, rail, drawer, keyboard, resize and search verified")
}
// Seed only the isolated test workspace with preferences opposite to macOS.
function workspaceWithOverrides() {
  const workspace = initial()
  const mode = matchMedia("(prefers-color-scheme: dark)").matches ? "light" : "dark"
  sessionStorage.setItem("traday.preferences", JSON.stringify({ appearance: mode }))
  Object.assign(workspace.boards[0], { style: { mode, color: "#ad4754" } })
  return workspace
}
function checkSystemTheme() {
  const mode = matchMedia("(prefers-color-scheme: dark)").matches ? "dark" : "light"
  const app = get(".app." + mode)
  assert(app && getComputedStyle(app).colorScheme === mode, "工作区未跟随系统外观")
  assert(
    !app.style.getPropertyValue("--accent") && !get('.board-links svg[style*="color"]'),
    "仍应用看板主题色",
  )
}
async function workspaceFlow() {
  const { listMethods } = await import("../src/lib/ipc/methods")
  if (sessionStorage.getItem("methods-reload")) {
    await wait(".method-detail", 300)
    assert(get(".method-detail")?.innerText.includes("复核现金流"), "重开后方法缺失")
    checkSystemTheme()
    const { workspacePrefs } = await import("../src/features/settings/preferences")
    const prefs = JSON.parse(workspacePrefs().getItem("traday.preferences") || "{}")
    assert(!("appearance" in prefs), "仍保存工作区外观")
    assert(
      !prefs.suggest &&
        !prefs.useMethods &&
        prefs.trustClientPermissions === true &&
        prefs.start === "methods",
      "研究授权或启动页未恢复",
    )
    sessionStorage.removeItem("methods-reload")
    await inArea(".method-detail", "删除方法")
    await inArea(".host-dialog", "确认删除")
    assert(!(await listMethods()).some((m) => m.kind === "experience"), "删除后仍有经验")
    status(
      "PASS navigation, methods, settings, reference, global search, versions, independent drafts, reload",
    )
    return
  }
  await wait(".board-links", 300)
  await wait(".scroller .empty")
  checkSystemTheme()
  const boards = (await invoke<Snapshot>("load_workspace")).document.boards
  assert(
    boards.every((b) => b.program.openUI === "root = Dashboard([])") && !get(".scroller .tile"),
    "首次启动写入了预设卡片",
  )
  assert(!get(".scroller")?.innerText.includes("添加组件"), "空看板仍有模板菜单")
  const originalTitle = boards[0].title
  const title = get(".dashboard-title h1 > *")!
  assert(title.innerText === originalTitle, "缺少看板名称")
  title.click()
  await sleep(100)
  assert(!get(".board-name") && get('.dashboard-title [aria-label="更多"]'), "单击标题进入了编辑态")
  await boardMenu()
  click("编辑看板")
  await arrangement(true)
  const changedTitle = originalTitle + "-draft"
  const savedTitle = async () => (await invoke<Snapshot>("load_workspace")).document.boards[0].title
  assert((await editBoardTitle(changedTitle, "Escape")) === originalTitle, "取消改名未恢复标题")
  assert((await editBoardTitle(changedTitle)) === changedTitle, "改名未进入草稿")
  assert((await savedTitle()) === originalTitle, "改名提前写入了看板")
  await inArea(".dashboard-title", "撤销")
  const restoredTitle = get(".dashboard-title h1")?.textContent
  assert(
    restoredTitle === originalTitle,
    "撤销改名未恢复标题 " + JSON.stringify([originalTitle, restoredTitle]),
  )
  get(".auto-arrange label")!.click()
  await wait('.auto-arrange [aria-checked="false"]')
  await arrangement(false)
  click("撤销")
  await wait('.auto-arrange [aria-checked="true"]')
  await inArea(".dashboard-title", "取消")
  checkBrowseActions()
  await boardMenu()
  click("编辑看板")
  assert((await editBoardTitle(changedTitle, "blur")) === changedTitle, "失焦未更新草稿")
  await inArea(".dashboard-title", "保存")
  await wait('.dashboard-title [aria-label="更多"]')
  checkBrowseActions()
  assert((await savedTitle()) === changedTitle, "保存看板后标题未更新")
  status("empty boards, edit-only title and switch, undo, cancel and save verified")
  click("收起助手")
  await wait('.assistant-slot[data-open="false"]')
  await inArea(".scroller .empty", "打开研究助手")
  await wait('.assistant-slot[data-open="true"]')
  await sleep(300)
  if (visibleComposer())
    assert(
      document.activeElement === visibleComposer(),
      "空看板入口未聚焦研究助手 " +
        [document.activeElement?.tagName, document.activeElement?.className, document.visibilityState],
    )
  status("empty board assistant focus verified")
  await setFilingDate("2026-10-10")
  checkBrowseActions()
  await setFilingDate("")
  checkBrowseActions()
  await verifyWindow()
  await switchBoards()
  await boardMenu()
  click("编辑看板")
  await sleep(150)
  const composer = visibleComposer()
  if (composer) {
    Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")!.set!.call(
      composer,
      "未发送的提问",
    )
    composer.dispatchEvent(new Event("input", { bubbles: true }))
    await sleep(100)
    click("收起助手")
    await wait('.assistant-slot[data-open="false"]')
    await sleep(250)
    window.dispatchEvent(new KeyboardEvent("keydown", { key: "n", metaKey: true, bubbles: true }))
    await wait('.assistant-slot[data-open="true"]')
    await sleep(300)
    assert(document.activeElement === composer && composer.value === "未发送的提问", "⌘N 未恢复输入框和草稿")
  }
  await inArea(".nav", "研究方法")
  if (composer) {
    assert(visibleComposer()?.value === "未发送的提问", "切页丢失输入内容")
    Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")!.set!.call(composer, "")
    composer.dispatchEvent(new Event("input", { bubbles: true }))
    await sleep(150)
  }
  await inArea(".work-title", "记录经验")
  await editField("方法标题", "复核现金流")
  await editField("方法正文", "收入增长时也核对经营现金流。")
  await editField("分组", "基本面")
  await editField("标签", "定期报告、利润")
  await inArea(".host-dialog", "保存")
  checkSelection("研究方法")
  await checkLayout(".method-detail")
  const [item] = await listMethods()
  assert(item && !item.enabled && item.revision === 1, "保存后不应默认启用")
  await inArea(".method-detail", "启用")
  await inArea(".host-dialog", "确认启用")
  await inArea(".method-detail", "在对话中引用")
  assert(get(".reference")?.innerText.includes("复核现金流"), "未生成引用")
  await inArea(".method-detail", "编辑方法")
  await editField("方法正文", "核对每期经营现金流。")
  await inArea(".host-dialog", "保存并保持启用")
  assert(!get(".reference"), "版本变化未取消引用")
  assert((await listMethods(item.id)).length === 3, "版本数有误")
  await inArea(".method-detail", "历史版本")
  await inArea(".host-dialog", "以此版本编辑")
  await inArea(".host-dialog", "保存并保持启用")
  assert(get(".method-detail")?.innerText.includes("收入增长"), "未恢复原版")
  for (const [section, create] of [
    ["研究规则", "新建规则"],
    ["投资画像", "撰写画像"],
  ]) {
    await inArea(".methods-page", section)
    await inArea(".work-title", create)
    if (section === "研究规则") await editField("方法标题", "供需")
    await editField("方法正文", "我重视需求能否持续。")
    await inArea(".host-dialog", "保存")
    await wait(".method-detail")
  }
  assert((await listMethods()).length === 3, "三类方法未独立存储")
  await inArea(".nav", "基础设置")
  checkSelection("基础设置")
  checkSystemTheme()
  assert(!/工作区外观|看板外观|主题色/.test(get(".settings-page")!.innerText), "基础设置仍显示外观选项")
  await checkLayout(".settings-page")
  await openSettingsSection("ai")
  await inArea(".settings-page", "重新检测")
  await openSettingsSection("assistant")
  const toggles = document.querySelectorAll<HTMLElement>(
    '.settings-page [data-settings-section="assistant"] [role=switch]',
  )
  assert(toggles.length === 3, "未展示三项研究助手开关")
  for (const toggle of [toggles[0], toggles[1]]) {
    toggle.click()
    await sleep(120)
    assert(toggle.getAttribute("aria-checked") === "false", "研究授权未关闭")
  }
  assert(toggles[2].getAttribute("aria-checked") === "false", "信任本机客户端权限默认应关闭")
  toggles[2].click()
  await sleep(120)
  assert(toggles[2].getAttribute("aria-checked") === "true", "信任本机客户端权限未开启")
  await openSettingsSection("general")
  const start = (await wait('select[aria-label="启动时打开"]')) as HTMLSelectElement
  start.value = "methods"
  start.dispatchEvent(new Event("change", { bubbles: true }))
  await sleep(100)
  await openSettingsSection("sources")
  await wait(".settings-page .connections")
  get(".board-links .nav-link")!.click()
  await sleep(200)
  await arrangement(true)
  assert(get('.dashboard-title [aria-label="撤销"]'), "导航切换丢失草稿")
  click("取消")
  await sleep(140)
  window.dispatchEvent(new KeyboardEvent("keydown", { key: "k", metaKey: true, bubbles: true }))
  await editField("搜索工作区", "基本面 利润")
  await inArea(".search-results", "复核现金流投资经验")
  await wait(".method-detail")
  assert(get(".method-detail")!.innerText.includes("复核现金流"), "跨页搜索结果未定位")
  window.dispatchEvent(new KeyboardEvent("keydown", { key: "k", metaKey: true, bubbles: true }))
  const query = await wait('input[aria-label="搜索工作区"]')
  for (const key of ["ArrowDown", "Enter"]) {
    query.dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true }))
    await sleep(130)
  }
  assert(get(".settings-page"), "搜索方向键没有选中基础设置")
  get(".board-links .nav-link")!.click()
  await wait(".board-page")
  sessionStorage.setItem("methods-reload", "1")
  location.reload()
}
async function liveMethods() {
  const { listMethods } = await import("../src/lib/ipc/methods")
  await verifyProvider()
  await inArea(".chat", "新对话")
  await input("我从几次复盘中总结出一条自己的投资经验，研究制造业公司，要把库存变化和收入增长放在一起看。")
  await wait(".method-suggestion", 3000)
  assert((await listMethods()).length === 0, "建议未经确认就写入")
  await inArea(".method-suggestion", "加入研究方法")
  await inArea(".host-dialog", "保存")
  const [m] = await listMethods()
  assert(m?.enabled && m.quote.includes("库存"), "没有保留用户引文")
  await inArea(".chat", "新对话")
  assert(!get(".method-suggestion") && !get(".reference"), "新对话仍携带上轮的经验或引用")
  await input("只根据我已启用的方法，查一下分析制造业公司时我关注哪两项变化？不查行情。")
  for (let i = 0; i < 2700; i++) {
    const answer = get(".agent")?.innerText ?? ""
    if (
      (answer.includes("库存") || answer.includes("存货")) &&
      (answer.includes("收入") || answer.includes("营收")) &&
      !generating() &&
      !get(".method-suggestion")
    ) {
      status("PASS real model proposed, confirmed, enabled and recalled method across threads")
      return
    }
    await sleep(50)
  }
  throw Error("模型未读取启用的经验 " + get(".chat")?.innerText.slice(-110))
}

async function liveTheme() {
  await verifyProvider()
  const before = await invoke<Snapshot>("load_workspace")
  status("asking native Codex for a public theme without tickers")
  await input("帮我把美股稀土相关主题的股票都画在一个卡片上，展示近期的股价")
  // The native test process owns the overall deadline. A long search can
  // legitimately run longer than a single data query.
  for (let i = 0; ; i++) {
    if (get(".proposal " + sourceButton)) break
    if (i % 400 === 100) {
      const steps = document.querySelectorAll(".agent .openui-tool-call__name")
      status("theme activity " + steps.length + " " + (steps[steps.length - 1]?.textContent ?? ""))
    }
    if (get(".proposal .notice") || (i > 100 && !generating() && !get(".proposal")))
      throw Error("主题图预览失败 " + get(".chat")!.innerText.slice(-180))
    await sleep(50)
  }
  await wait(".proposal " + sourceButton)
  const timeline = await wait(".agent button.openui-behind-the-scenes__toggle")
  if (timeline.getAttribute("aria-expanded") !== "true") timeline.click()
  await wait(".openui-behind-the-scenes__items")
  const steps = Array.from(
    document.querySelectorAll(".agent .openui-tool-call__name"),
    (s) => s.textContent,
  ).join(" ")
  assert(steps.includes("网页搜索"), "未收到原生网页搜索事件 " + steps.slice(0, 135))
  const source = await inspectSource(".proposal", "")
  assert(source.count > 0, "图表没有实际查询结果")
  assert((await invoke<Snapshot>("load_workspace")).revision === before.revision, "未确认就写入了看板")
  status(
    "PASS native web search, theme preview and live data " +
      source.count +
      " " +
      source.request.slice(0, 145),
  )
}

// Use a previous live_codex_theme output to check the native renderer and
// real data bindings without starting another model turn.
function themeReplay(setup: Awaited<ReturnType<typeof boot>>) {
  const [result] = Object.values(
    import.meta.glob("../.test-output/native-theme-result.json", { eager: true, import: "default" }),
  )
  assert(result, "请先运行 live_codex_theme 取得真实模型输出")
  const workspace = setup.snapshot.document
  const board = { ...workspace.boards[0], id: "test" }
  const proposed = preview(
    result,
    { ...workspace, boards: [board] },
    board.id,
    setup.catalog.tools.map((t) => t.name),
  )
  assert("p" in proposed, "未生成图表预览")
  workspace.boards[0].program = add(board, proposed.p).program
}

async function liveScript() {
  const board = async () => (await invoke<Snapshot>("load_workspace")).document.boards[0]
  if (sessionStorage.getItem("quickjs-reload")) {
    const saved = await board()
    assert(saved.program.scripts?.length === 1, "重开后计算脚本丢失")
    await renderedCard(".scroller .tile")
    const source = await inspectSource(".scroller .tile", "Yahoo Finance")
    assert(source.count > 0, "重开后没有真实计算结果")
    sessionStorage.removeItem("quickjs-reload")
    status("PASS real Codex script, QuickJS, preview, pin, reload and provenance")
    return
  }
  await verifyProvider()
  status("generate a local calculation with Codex")
  await input(
    "请使用 openui_create_script 编写一个本地脚本，取 NFLX 最近60个交易日真实收盘价，计算每一天相对于区间内截至当天最高收盘价的回撤百分比。只用这一个脚本的 Query，在聊天中画一张可固定的折线图，不新建看板。",
  )
  for (let i = 0; i < 3000; i++) {
    if (get(".proposal " + sourceButton)) break
    if ((i > 110 && !generating()) || get(".proposal .notice"))
      throw Error("脚本预览失败 " + get(".chat")!.innerText.slice(-180))
    await sleep(55)
  }
  await inspectSource(".proposal", "Yahoo Finance")
  assert(!(await board()).program.scripts, "试跑提前保存")
  click("固定到看板")
  await wait(".reference")
  await renderedCard(".scroller .tile")
  const saved = await board()
  const scripts = saved.program.scripts
  assert(
    scripts?.length === 1 &&
      scripts[0].tools.includes("price_history") &&
      saved.program.openUI.includes(scripts[0].name),
    "计算未绑定",
  )
  sessionStorage.setItem("quickjs-reload", "1")
  location.reload()
}
async function testFirstJournalEntry() {
  const summary = "等待下一次披露，再复核原判断。"
  const { entries, days, tickers } = await listJournal()
  if (sessionStorage.getItem("journal-reload")) {
    assert(entries.length === 1 && entries[0].symbol === "TEST", "Expected one saved entry")
    assert(
      tickers.length === 1 && tickers[0].symbol === "TEST" && days.length === 0,
      "Unexpected journal records",
    )
    const cell = await wait(".jm-cell")
    assert(cell.innerText.includes(summary), "Journal text missing after reload")
    cell.click()
    await wait(".jd-dpad")
    const history = await journalEntryHistory(entries[0].id)
    assert(history.length === 1 && history[0].summary === summary, "Incorrect entry history")
    status("PASS empty journal, first entry, reload and history")
    return
  }
  assert(!entries.length && !days.length && !tickers.length, "New journal must be empty")
  const actions = await wait(".jm-empty-actions")
  assert(actions.querySelectorAll("button").length === 1, "Expected a single first-entry action")
  await inArea(".jm-empty-actions", "记第一笔日记")
  const symbol = await wait(".jf-form .jf-grid-4 input")
  assert(symbol instanceof HTMLInputElement && symbol.value === "", "New entry should have no ticker")
  fill(symbol, "test")
  await sleep(70)
  const field = await wait(".jf-form input[maxlength='280']")
  assert(field instanceof HTMLInputElement && field.value === "", "New entry should have no thesis")
  fill(field, summary)
  await sleep(70)
  await inArea(".jf-form", "保存日记")
  await wait(".jm-cell")
  sessionStorage.setItem("journal-reload", "1")
  location.reload()
}

export async function bootNative() {
  if (import.meta.env.VITE_JOURNAL === "1") {
    sessionStorage.setItem("workspace.page", "journal")
    const setup = await boot(initial)
    void testFirstJournalEntry().catch((e) => status("FAIL " + String(e).slice(0, 220)))
    return setup
  }
  const setup = await boot(
    import.meta.env.VITE_LIVE_CHAT === "1" ||
      import.meta.env.VITE_LIVE_SCRIPT === "1" ||
      import.meta.env.VITE_LIVE_THEME
      ? initial
      : import.meta.env.VITE_WORKSPACE === "1"
        ? workspaceWithOverrides
        : pricesOnly
          ? pricesWorkspace
          : liveWorkspace,
  )
  if (import.meta.env.VITE_LIVE_THEME === "replay") {
    try {
      themeReplay(setup)
    } catch (error) {
      status("FAIL theme replay " + String(error).slice(0, 170))
      return setup
    }
  }
  void nativeTests()
  return setup
}

async function nativeTests() {
  window.addEventListener("error", (e) => status("FAIL " + String(e.message).slice(0, 170)))
  window.addEventListener("unhandledrejection", (e) => status("FAIL " + String(e.reason).slice(0, 170)))
  try {
    if (import.meta.env.VITE_LIVE_CHAT === "1") return await sharedChat()
    if (import.meta.env.VITE_LIVE_THEME === "1") return await liveTheme()
    if (import.meta.env.VITE_LIVE_THEME === "replay") {
      const card = await renderedCard(".scroller .tile")
      assert(document.querySelectorAll(".scroller .tile").length === 1, "主题走势应合并在一张卡片")
      const data = await inspectSource(".scroller .tile", "")
      assert(data.count > 0, "没有真实行情数据")
      assert(card.querySelector("svg:not(.lucide),canvas,[role=img]"), "未生成可视化")
      assert(!card.querySelector("a[href]"), "卡片包含外部跳转")
      status("PASS native theme replay with live data " + data.count + " " + data.request.slice(0, 140))
      return
    }
    if (import.meta.env.VITE_LIVE_SCRIPT === "1") return await liveScript()
    if (import.meta.env.VITE_WORKSPACE === "1") return await workspaceFlow()
    if (runCardTools) status("starting grid " + document.visibilityState)
    await wait(".tile", 300)
    if (runCardTools) return await cardTools()
    if (import.meta.env.VITE_LIVE_METHODS === "1") return await liveMethods()
    if (import.meta.env.VITE_FILTERS === "1") return await inspectAndAsk()
    if (import.meta.env.VITE_SINGLE_CARD === "1") {
      if (import.meta.env.VITE_COEDIT === "1" && !sessionStorage.getItem("single-card")) await sharedDraft()
      await singleCard()
      return
    }
    if (import.meta.env.VITE_LIVE_TABLE === "1") {
      await tableFlow()
      return
    }
    if (import.meta.env.VITE_LIVE_BOARD === "1") {
      await generatedBoard()
      return
    }
    if (["1", "typo"].includes(import.meta.env.VITE_REAL_STOCK)) {
      await realStock()
      return
    }
    if (import.meta.env.VITE_LIVE_SEC === "1") {
      await realSec()
      return
    }
    if (sessionStorage.getItem("reload-check")) {
      const program = (await invoke<Snapshot>("load_workspace")).document.boards[0].program.openUI
      assert(program === sessionStorage.getItem("reload-check"), "重开后看板程序不一致")
      await renderedCard("[data-card=marketCard]")
      for (let i = 0; i < 400 && !get(".scroller")!.innerText.includes("均线"); i++) await sleep(50)
      assert(
        document.querySelectorAll(".scroller .tile").length === 3 &&
          get(".scroller")!.innerText.includes("均线"),
        "重开丢失组件 " + get(".scroller")!.innerText.slice(-155),
      )
      sessionStorage.removeItem("reload-check")
      status("PASS Codex generate, pin, move, patch, undo, apply and reload")
      return
    }
    await switchBoards()
    await verifyPublicBoard()
    if (import.meta.env.VITE_LIVE_TEST === "1") await live()
    else status("PASS real market, SEC and filing dates")
  } catch (e) {
    status("FAIL " + String(e).slice(0, 215) + " " + (e instanceof Error ? e.stack?.slice(0, 195) : ""))
  }
}
