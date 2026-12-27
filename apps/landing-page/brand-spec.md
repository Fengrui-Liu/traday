# Traday Website Visual Specification

## Editorial Aesthetic (Light & Dark)

The landing page uses a quiet editorial aesthetic inspired by archival paper and ink, supporting both **Light** and **Dark** appearance automatically via `color-scheme: light dark` and `light-dark()` tokens in [src/styles.css](./src/styles.css):

- **Light mode**: Paper white `#ffffff` background, charcoal ink `#1d1d1f`, muted secondary `#67676d`, warm gold interactive accent `#825c24`, serif display gold `#866840`, and warm gold marker `#aa7e45`.
- **Dark mode**: Deep obsidian `#111113` background, archival off-white `#f3f1ec`, neutral silver secondary `#a6a5ac`, burnished gold interactive accent `#d9ad68`, serif display gold `#d4a965`, and marker `#c89b54`.
- **Opening spread** uses the same English headline in both languages. “Trade ideas today.” appears in ink above “Track them tomorrow.” in gold italic serif. Each sentence has its own line on desktop and mobile. The Chinese subtitle reads “把对话变成看板，让时间验证判断。”
- **Typography** pairs system sans with Songti for Chinese serif accents and the Latin serif stack (Iowan Old Style, New York, Palatino Linotype, Georgia) for English, including the shared headline. Section headings for the board, watchlist and journal use the serif stack. The controls, prompts and financial figures use the system sans.
- **Floating Controls**: A small top-right control group (`.site-controls`) provides instant `EN` / `中文` language switching and a two-state system-reverting theme toggle without introducing a heavy navigation bar over the opening spread.

## Interactive Sections

- **Conversational research board** pairs an opening request with a follow-up for each view. Selecting margins and cash flow, price and valuation, or peer comparisons changes both the dialogue and the chart. A single row of company marks and sparklines sits below the two questions, above the plots. It supports dragging, arrow keys and pausing. Switching companies keeps the questions and updates the chart and three price targets.
- **Conviction Matrix & Scroll Stage**: A three-row PE + stance + three-tier target price table (Bear · Base · Bull) transitions seamlessly into a pinned three-chapter scroll walkthrough (Quarters → Cash Flow → Target Review).
- **Investment Journal**: A gold bookmark anchors the original `v1` thesis alongside switchable `v1`/`v2` daily revisions that tie naturally back to news updates.
- **Local & Private**: A generative curve imprint ([src/imprint.js](./src/imprint.js)) accompanies plain-language read-only boundaries and scoped AI context disclosures—free of technical implementation jargon.
- **Brand** — The hero and desktop sidebar share [the B1 page-turn mark and semibold Traday lettering](../../assets/brand/brand.css). The lifted leaf is muted gold on warm black in light mode and pale gold on ivory in dark mode. [The small mark](../../assets/brand/brand-mark-small.svg) opens up the folds for the assistant and browser tabs.
- **Footer** — The closing particles spell Traday. The footer links back to the top with just the small mark and the localized descriptor. On narrow screens, the links sit below this pair.

## Particle Motion

[src/particles.js](./src/particles.js) morphs 12,300 continuous points across the opening pages, board rails, trend curves, cash sphere, calendar dates, privacy imprint, and final [Traday wordmark](./scripts/export-glyphs.swift). [src/painter.js](./src/painter.js) renders each particle's depth, specular highlight, and lens blur via WebGL (with a Canvas 2D fallback), adapting both ink and gold reflectance live to light and dark themes. Hover radius is 32 px on desktop and 23 px on touch/mobile; `prefers-reduced-motion: reduce` freezes continuous motion while preserving full interactivity.
