const STORAGE_KEY = 'traday.website.lang';

const brand = {
  title: 'Traday · Trade ideas today. Track them tomorrow.',
  heroTitleLead: 'Trade ideas today.',
  heroTitleAccent: 'Track them tomorrow.',
};

export const messages = {
  'zh-Hans': {
    htmlLang: 'zh-Hans',
    ...brand,
    description: '通过对话生成投研看板，跟踪自选股，用财报和投资日记检验投资判断。',
    controlsRegion: '显示偏好',
    langButton: 'EN',
    langButtonAria: 'Switch to English',
    switchToDark: '切换为深色主题',
    switchToLight: '切换为浅色主题',
    heroLead: '把对话变成看板，让时间验证判断。',
    boardKicker: '研究助手',
    boardTitle: '一句话，一张投研看板。',
    boardLead: '从单股走势到多股对比，看板随对话更新。',
    promptBarAria: '选择投研对话',
    promptStartTag: '提问',
    promptTag: '追问',
    promptCashStart: '绘制近八个季度的毛利率曲线。',
    promptCashStartShort: '绘制近四个季度的毛利率曲线。',
    promptValuationStart: '绘制近 40 个交易日的收盘价走势。',
    promptPeersStart: '对比自选股的最新毛利率。',
    promptCashLabel: '毛利率与现金流',
    promptCashText: '加入自由现金流，对比两者走势。',
    promptValuationLabel: '走势与估值',
    promptValuationText: '当前市盈率处于近五年的什么分位？',
    promptPeersLabel: '自选股对比',
    promptPeersText: '加入市盈率，对比各家估值。',
    targetCardTitle: '三档目标价',
    targetBear: '保守',
    targetBase: '基准',
    targetBull: '乐观',
    watchlistAria: '自选股',
    rangeAria: '季度范围',
    range4: '近四季',
    range8: '近八季',
    pauseWall: '暂停自选股滚动',
    playWall: '播放自选股滚动',
    marginTitle: '毛利率',
    marginUnit: '%',
    marginAria: '毛利率，选择季度可同时查看自由现金流',
    marginSource: '财务指标附表',
    cashTitle: '自由现金流',
    cashUnit: '亿美元',
    cashAria: '自由现金流，选择季度可同时查看毛利率',
    cashSource: '现金流量表',
    priceTitle: '近 40 日收盘价',
    priceUnit: '美元',
    priceAria: '40 日收盘走势，选择交易日查看收盘价',
    priceSource: '日线行情',
    valuationTitle: '五年估值分位',
    valuationUnit: 'PE',
    valuationLow: '低位',
    valuationMedian: '中位数',
    valuationHigh: '高位',
    valuationRangeLabel: '近 5 年区间',
    valuationBandSource: '历史估值分位',
    peersTitle: '自选股对比',
    peersCaption: '选择公司切换看板',
    peersMarginCol: '最新毛利率',
    peersPeCol: '当前 PE',
    peersPercentileCol: '历史分位',
    peersSource: '自选股数据',
    reportKicker: '自选股',
    reportTitle: '每只股票，一份跟踪计划。',
    reportLead: '一览投资判断、三档目标价与复核重点。',
    reportTableAria: '12 月 15 日自选股追踪表',
    colWatchlist: '自选股',
    colPe: 'PE',
    colStance: '判断',
    colTargets: '保守 · 基准 · 乐观',
    colNextCheck: '复核重点',
    row1Aria: '自选股 1',
    row1Stance: '看多 → 观望',
    row1Next: '客户回款与自由现金流',
    row2Aria: '自选股 2',
    row2Stance: '看多',
    row2Next: '毛利率与经营现金流',
    row3Aria: '自选股 3',
    row3Stance: '观望',
    row3Next: '交付进度与毛利率',
    timelineAria: '财报与判断追踪',
    studyKicker: '财报追踪',
    chapterTrendTitle: '毛利率连升五季，<br />自由现金流回落。',
    chapterTrendBody: '本季自由现金流从 12.3 亿降至 9.8 亿美元。',
    chapterCashTitle: '回款放缓，<br />还是支出增加？',
    chapterCashBody: '自由现金流减少 2.5 亿美元。<br />重点核查应收账款与资本支出。',
    chapterD14Title: '待回款确认，<br />再评估目标价。',
    chapterD14Body: '基准目标价 140 美元。<br />若按期回款，考虑上调至 155 美元。',
    chapterD15Title: '回款延期，<br />从看多转为观望。',
    chapterD15Body: '基准目标价由 140 美元下调至 132 美元。',
    periodAria: '查看哪一季的数据',
    priorQuarter: '上季',
    currentQuarter: '本季',
    datesAria: '选择复核日期',
    dec14: '12 月 14 日',
    dec15: '12 月 15 日',
    tracksAria: '追踪章节',
    track1: '季度对比',
    track2: '现金流分析',
    track3: '目标价复核',
    journalKicker: '投资日记',
    journalTitle: '回到决策那一天。',
    journalLead: '从看多到观望，逐日回看判断依据。',
    monthLabel: '2026 年 12 月',
    calstripAria: '按日期翻看日记',
    prevDayAria: '切换到 14 日',
    nextDayAria: '切换到 15 日',
    entryAria: '投资日记',
    originalTitle: '初始判断',
    originalQuote: '毛利率与现金流背离。<br />关键在于客户能否按期付款。',
    days: {
      14: {
        version: 'v1',
        dateLabel: '12 月 14 日　周一',
        title: '待核实',
        summary: '基准目标价维持在 140 美元。若按期回款，考虑上调至 155 美元。',
        next: '核查资本支出与应收账款变动。',
        target: '保守 $105 · 基准 $140 · 乐观 $165',
      },
      15: {
        version: 'v2',
        dateLabel: '12 月 15 日　周二',
        title: '次日修订',
        summary: '回款延期，转为观望。基准目标价降至 132 美元。',
        next: '核查其他客户的回款进度。',
        target: '保守 $100 · 基准 $132 · 乐观 $158',
      },
    },
    privacyKicker: '数据隐私',
    privacyTitleLead: '投研资料，',
    privacyTitleAccent: '本机保存。',
    privacyLead: '可用 Ollama 或 LM&nbsp;Studio 运行本地模型。',
    privacyDt1: '市场数据',
    privacyDd1: '以只读方式获取行情、财报与资讯。<span>绝不连接券商账户</span>，不执行交易。',
    closingLine: '用下一份财报，检验今天的判断。',
    footerTag: '个人投资智能体',
    footerSupport: '支持 Codex、Claude Code、Antigravity 及本地模型。',
    footerGithub: 'GitHub',
    backToTop: '回到顶部',
  },
  en: {
    htmlLang: 'en',
    ...brand,
    description:
      'Build a research board in chat, track your watchlist and revisit your thesis as new earnings come in.',
    controlsRegion: 'Display preferences',
    langButton: '中文',
    langButtonAria: '切换为简体中文',
    switchToDark: 'Switch to dark theme',
    switchToLight: 'Switch to light theme',
    heroLead: 'Build a research board in chat. Test your thesis over time.',
    boardKicker: 'Research assistant',
    boardTitle: 'One prompt. One board.',
    boardLead: 'Add a metric or compare companies with a follow-up.',
    promptBarAria: 'Choose a research topic',
    promptStartTag: 'Ask',
    promptTag: 'Follow up',
    promptCashStart: 'Chart gross margin over the last eight quarters.',
    promptCashStartShort: 'Chart gross margin over the last four quarters.',
    promptValuationStart: 'Chart closing prices for the last 40 trading days.',
    promptPeersStart: 'Compare gross margins across my watchlist.',
    promptCashLabel: 'Margin & cash',
    promptCashText: 'Compare it with free cash flow.',
    promptValuationLabel: 'Price & valuation',
    promptValuationText: 'Where does the current P/E rank over five years?',
    promptPeersLabel: 'Compare stocks',
    promptPeersText: 'Add P/E ratios to compare valuations.',
    targetCardTitle: 'Price targets',
    targetBear: 'Bear',
    targetBase: 'Base',
    targetBull: 'Bull',
    watchlistAria: 'Watchlist',
    rangeAria: 'Quarter range',
    range4: '4 quarters',
    range8: '8 quarters',
    pauseWall: 'Pause watchlist ticker',
    playWall: 'Play watchlist ticker',
    marginTitle: 'Gross margin',
    marginUnit: '%',
    marginAria: 'Gross margin; select a quarter to inspect free cash flow alongside it',
    marginSource: 'Financial Metrics Schedule',
    cashTitle: 'Free cash flow',
    cashUnit: '$B',
    cashAria: 'Free cash flow; select a quarter to inspect gross margin alongside it',
    cashSource: 'Cash Flow Statement',
    priceTitle: '40-day closing prices',
    priceUnit: 'USD',
    priceAria: '40-day closing price trend; select a session to inspect the close',
    priceSource: 'Daily Price History',
    valuationTitle: 'Five-year P/E range',
    valuationUnit: 'PE',
    valuationLow: 'Low',
    valuationMedian: 'Median',
    valuationHigh: 'High',
    valuationRangeLabel: '5-year range',
    valuationBandSource: 'Valuation Percentiles',
    peersTitle: 'Watchlist comparison',
    peersCaption: 'Select a company to update the board',
    peersMarginCol: 'Gross margin',
    peersPeCol: 'PE',
    peersPercentileCol: 'Percentile',
    peersSource: 'Watchlist Snapshot',
    reportKicker: 'Watchlist',
    reportTitle: 'A plan for every stock.',
    reportLead: 'Compare price targets, investment theses and key signals.',
    reportTableAria: 'December 15 watchlist review',
    colWatchlist: 'Company',
    colPe: 'PE',
    colStance: 'Stance',
    colTargets: 'Bear · Base · Bull',
    colNextCheck: 'Key signals',
    row1Aria: 'Watchlist company 1',
    row1Stance: 'Bullish → Watch',
    row1Next: 'Receivables & free cash flow',
    row2Aria: 'Watchlist company 2',
    row2Stance: 'Bullish',
    row2Next: 'Gross margin & operating cash',
    row3Aria: 'Watchlist company 3',
    row3Stance: 'Watch',
    row3Next: 'Delivery pace & margin',
    timelineAria: 'Filing and target review walkthrough',
    studyKicker: 'Earnings review',
    chapterTrendTitle: 'Margins rose.<br />Cash flow fell.',
    chapterTrendBody:
      'Gross margin rose for a fifth straight quarter.<br />Free cash flow fell by $250M.',
    chapterCashTitle: 'Slower payments<br />or higher capex?',
    chapterCashBody: 'Check receivables and capex to trace the $250M drop.',
    chapterD14Title: 'Target on hold<br />until payment.',
    chapterD14Body: 'The base target stays at $140. An on-time payment could justify $155.',
    chapterD15Title: 'Payment delayed.<br />Outlook revised.',
    chapterD15Body: 'The base target falls from $140 to $132.',
    periodAria: 'Select quarter to inspect',
    priorQuarter: 'Prior Q',
    currentQuarter: 'Current Q',
    datesAria: 'Select review date',
    dec14: 'Dec 14',
    dec15: 'Dec 15',
    tracksAria: 'Walkthrough chapters',
    track1: 'Quarters',
    track2: 'Cash flow',
    track3: 'Target review',
    journalKicker: 'Investment journal',
    journalTitle: 'Revisit your thesis.',
    journalLead: 'Trace the evidence behind each revision.',
    monthLabel: 'December 2026',
    calstripAria: 'Browse journal by date',
    prevDayAria: 'Switch to December 14',
    nextDayAria: 'Switch to December 15',
    entryAria: 'Investment journal entry',
    originalTitle: 'Original thesis',
    originalQuote: 'Margins rose. Cash flow fell.<br />Will payment arrive on time?',
    days: {
      14: {
        version: 'v1',
        dateLabel: 'Dec 14 · Mon',
        title: 'To verify',
        summary: 'My base target is $140. I’ll consider $155 if payment arrives on time.',
        next: 'Check changes in capex and receivables.',
        target: 'Bear $105 · Base $140 · Bull $165',
      },
      15: {
        version: 'v2',
        dateLabel: 'Dec 15 · Tue',
        title: 'Revision',
        summary: 'Payment delayed. I put my bullish thesis on hold and cut my base target to $132.',
        next: 'Check whether other customers are also paying late.',
        target: 'Bear $100 · Base $132 · Bull $158',
      },
    },
    privacyKicker: 'Privacy',
    privacyTitleLead: 'Your research, ',
    privacyTitleAccent: 'saved locally.',
    privacyLead: 'Run models on your device with Ollama or LM&nbsp;Studio.',
    privacyDt1: 'Market data',
    privacyDd1:
      'Read-only access to quotes, filings and news. <span>No brokerage connections or trading.</span>',
    closingLine: 'Test today’s thesis against the next earnings report.',
    footerTag: 'Personal Investing Agent',
    footerSupport: 'Works with Codex, Claude Code, Antigravity and local models.',
    footerGithub: 'GitHub',
    backToTop: 'Back to top',
  },
};

export function normalizeLang(raw) {
  if (!raw) return null;
  const value = String(raw).trim().toLowerCase();
  if (value === 'en' || value.startsWith('en-')) return 'en';
  if (value === 'zh' || value.startsWith('zh-')) return 'zh-Hans';
  return null;
}

export function resolveInitialLang({ search = '', stored = null, navigatorLang = 'zh-Hans' } = {}) {
  const fromQuery = normalizeLang(new URLSearchParams(search).get('lang'));
  if (fromQuery) return fromQuery;
  const fromStorage = normalizeLang(stored);
  if (fromStorage) return fromStorage;
  return normalizeLang(navigatorLang) ?? 'en';
}

export function formatCashReading(cashHundredMillions, lang) {
  if (lang === 'en') {
    const billions = cashHundredMillions / 10;
    return Math.abs(billions) >= 10 ? billions.toFixed(1) : billions.toFixed(2);
  }
  return cashHundredMillions.toFixed(1);
}

export function formatCashPhrase(cashHundredMillions, lang) {
  const value = formatCashReading(cashHundredMillions, lang);
  return lang === 'en' ? `Free cash flow $${value}B` : `自由现金流 ${value} 亿美元`;
}

export function formatBoardValueText({ period, margin, cash, source, lang }) {
  const m = margin.toFixed(1);
  if (lang === 'en') {
    const c = formatCashReading(cash, 'en');
    return `${period} gross margin ${m}%, free cash flow $${c}B. Source: ${source}.`;
  }
  return `${period} 毛利率 ${m}%，自由现金流 ${cash.toFixed(1)} 亿美元。数据见${source}。`;
}

export function formatPriceSession({ session, total, price, lang }) {
  if (lang === 'en') {
    return `Session ${session} of ${total} · Close $${price.toFixed(2)}`;
  }
  return `第 ${session} / ${total} 交易日 · 收盘 $${price.toFixed(2)}`;
}

export function formatPercentileLabel(percentile, lang) {
  if (lang === 'en') {
    const zone = percentile <= 35 ? 'Lower band' : percentile >= 65 ? 'Upper band' : 'Mid band';
    return `P${percentile} · ${zone}`;
  }
  const zone = percentile <= 35 ? '偏低区间' : percentile >= 65 ? '偏高区间' : '中枢区间';
  return `P${percentile} · ${zone}`;
}

export function formatStockAria({ index, price, change, lang }) {
  const abs = Math.abs(change).toFixed(2);
  if (lang === 'en') {
    const dir = change < 0 ? 'down' : 'up';
    return `Watchlist company ${index + 1}, $${price.toFixed(2)}, ${dir} ${abs}%`;
  }
  const dir = change < 0 ? '下跌' : '上涨';
  return `自选股 ${index + 1}，${price.toFixed(2)} 美元，${dir} ${abs}%`;
}

export function formatStudyAria({ step, quarter, day, margin, cash, target, lang }) {
  const m = margin.toFixed(1);
  const cashPhrase = formatCashPhrase(cash, lang);
  if (lang === 'en') {
    const q = quarter ? 'Current quarter' : 'Prior quarter';
    return [
      `${q} gross margin ${m}%, ${cashPhrase.toLowerCase()}.`,
      `${q} ${cashPhrase.toLowerCase()}.`,
      `December ${day} review: ${target}.`,
    ][step];
  }
  const q = quarter ? '本季' : '上季';
  return [
    `${q}毛利率 ${m}%，${cashPhrase}`,
    `${q}${cashPhrase}`,
    `12 月 ${day} 日复核，${target}。`,
  ][step];
}

export function formatDateline(target, version, lang) {
  if (lang === 'en') {
    return `${target} · ${version}`;
  }
  return `${target}　·　${version}`;
}

export function formatPickDayAria(day, lang) {
  return lang === 'en' ? `Open journal for December ${day}` : `翻到 12 月 ${day} 日的日记`;
}

export function createI18n() {
  let stored = null;
  try {
    stored = localStorage.getItem(STORAGE_KEY);
  } catch {
    stored = null;
  }
  let lang = resolveInitialLang({
    search: location.search,
    stored,
    navigatorLang: navigator.language,
  });
  const listeners = new Set();

  function setLang(next, { persist = true } = {}) {
    const normalized = normalizeLang(next);
    if (!normalized) return lang;
    lang = normalized;
    if (persist) {
      try {
        localStorage.setItem(STORAGE_KEY, lang);
      } catch {
        // Ignore blocked storage.
      }
    }
    applyDom();
    for (const listener of listeners) listener(lang, messages[lang]);
    return lang;
  }

  function applyDom() {
    const dict = messages[lang];
    document.documentElement.lang = dict.htmlLang;
    document.title = dict.title;
    const desc = document.querySelector('meta[name="description"]');
    if (desc) desc.content = dict.description;

    for (const el of document.querySelectorAll('[data-i18n]')) {
      const key = el.dataset.i18n;
      if (Object.hasOwn(dict, key)) el.textContent = dict[key];
    }
    for (const el of document.querySelectorAll('[data-i18n-html]')) {
      const key = el.dataset.i18nHtml;
      if (Object.hasOwn(dict, key)) el.innerHTML = dict[key];
    }
    for (const el of document.querySelectorAll('[data-i18n-aria]')) {
      const key = el.dataset.i18nAria;
      if (Object.hasOwn(dict, key)) el.setAttribute('aria-label', dict[key]);
    }
    for (const el of document.querySelectorAll('[data-i18n-source]')) {
      const key = el.dataset.i18nSource;
      if (Object.hasOwn(dict, key)) el.dataset.source = dict[key];
    }
  }

  window.addEventListener('storage', (event) => {
    if (event.key === STORAGE_KEY) {
      const next = normalizeLang(event.newValue);
      if (next && next !== lang) setLang(next, { persist: false });
    }
  });

  return {
    get lang() {
      return lang;
    },
    get t() {
      return messages[lang];
    },
    setLang,
    toggle() {
      return setLang(lang === 'zh-Hans' ? 'en' : 'zh-Hans');
    },
    applyDom,
    subscribe(listener) {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
  };
}
