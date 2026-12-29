# Traday UI Design & Layout Constraints

This document defines the canonical visual, layout, and interaction constraints for Traday's macOS desktop interface (`apps/desktop/`). All UI changes must adhere to these rules, grounded in [Apple Human Interface Guidelines — Layout](https://developer.apple.com/design/human-interface-guidelines/layout) and macOS native clarity.

## 1. Core Principles

- **Flat 2D clarity, zero 3D decoration**: No 3D bevels, faux glassmorphism, glow orbs, purple/blue AI gradients, or heavy drop shadows. Use flat surfaces, crisp `1px` hairlines, and negative space to express hierarchy.
- **Reading-first minimalism**: Optimize for long-form investment reasoning, scannable tables, and exact numerical comparison without visual clutter.
- **Single unified brand accent**: Use one refined bronze accent across chrome, navigation, tabs, and primary actions. Reserve green/red strictly for semantic market polarity (price change, target upside/downside) and invalidation warnings.
- **Honest OpenUI architecture**: Boards render inside OpenUI's 24-column `react-grid-layout` (`apps/desktop/src/features/boards/DashboardGrid.tsx`) and assistant proposals render as standalone `<Surface>` cards in the right pane (`apps/desktop/src/features/assistant/ArtifactCards.tsx`). Do not design patterns that conflict with OpenUI's tile/surface model.
- **Domain-accurate iconography**: Never use generic AI cliché icons (`Sparkles`). Choose concrete domain icons (`NotebookPen`, `BookOpen`, `ShieldAlert`, `ChartSpline`, `Cpu`, `MessageSquareText`, `Clock`).

## 2. Color System & Contrast

Defined in [base.css](apps/desktop/src/styles/base.css), [shared.css](apps/desktop/src/styles/shared.css), [window-chrome.css](apps/desktop/src/styles/window-chrome.css), and synced with OpenUI via [theme.ts](apps/desktop/src/styles/theme.ts).

| Token | Light Mode | Dark Mode | Role |
| --- | --- | --- | --- |
| `--page` | `#f7f7f5` | `#141416` | Main window canvas |
| `--panel` | `#ffffff` | `#1c1c1f` | Primary reading sheets, cards, matrix cells, assistant pane |
| `--surface` | `#f2f2ef` | `#232327` | Borderless recessed grouping fills (target strips, neutral pills, skeletons) |
| `--sidebar-fill` | `#f0f0ed` | `#19191c` | Left navigation rail |
| `--ink` | `#1d1d1f` | `#f3f2ee` | Primary labels and reading prose |
| `--muted` | `#636366` | `#98989d` | Secondary metadata, axis ticks, captions |
| `--hair` | `#e5e5e3` | `#2d2d32` | Crisp `1px` structural hairlines |
| `--hover` | `#ecece9` | `#28282d` | Quiet hover fill |
| `--accent` / `--control-ink` | `#8c6226` | `#d9ad68` | Unified brand accent (primary CTAs, active nav/tabs, Base target anchor) |
| `--accent-ink` | `#ffffff` | `#1a140a` | Foreground text on filled `--accent` surfaces |
| `--j-up` | `#1f7a4d` | `#52c48c` | Positive market return / upside / favorable valuation |
| `--j-down` | `#c43e2f` | `#eb786a` | Negative market return / downside / invalidation alert |
| `--j-warn` | `#9a5b13` | `#e0a958` | Cautionary banners and mixed evidence |

**Contrast rules**:

- Primary text and interactive accent labels must maintain WCAG AA contrast (`>= 4.5:1`).
- Keep OpenUI's `tradayLightTheme` / `tradayDarkTheme` in [theme.ts](apps/desktop/src/styles/theme.ts) strictly synchronized with `--accent` and `--accent-ink`.

## 3. Typography & Numeric Alignment

- **UI & reading stack**: `-apple-system, BlinkMacSystemFont, "PingFang SC", sans-serif` with `-webkit-font-smoothing: antialiased`.
- **Code & mono stack**: `"SF Mono", Menlo, monospace`.
- **Tabular numbers**: Enforce `font-variant-numeric: tabular-nums` across `.app`, matrix tables, target strips, valuation bands, and financial tables so digits align vertically.
- **Type hierarchy**:
  - Page title (`h1`): `22px`, weight `650`, `letter-spacing: -0.015em` (`19px` in detail headers and narrow containers).
  - Section / card heading (`h2`): `14px`, weight `650`.
  - Thesis prose (`.jd-prose`): `13.5px`, `line-height: 1.72`, `max-width: 74ch` for comfortable reading measure.
  - Controls & table body: `12px–13px`; metadata, ticks, and pills: `10.5px–11.5px`.

## 4. Spatial Rhythm, Margins & Concentric Radii

- **4pt spacing scale**: `--space-1: 4px`, `--space-2: 8px`, `--space-3: 12px`, `--space-4: 16px`, `--space-5: 20px`, `--space-6: 24px`.
- **Proximity grouping**: Keep inter-group spacing (`16px–20px`) at least `2x` intra-group spacing (`8px`). Avoid wrapping groups inside multi-level nested rounded boxes; separate related items with negative space, `1px` hairlines, or borderless `--surface` strips.
- **Shared alignment edges**: All top-level workspace pages (`Boards`, `Journal`, `News`, `Methods`, `Settings`) share a uniform `--margin-x: 20px` horizontal margin, tightening cleanly to `16px` under `@container (max-width: 640px)`.
- **Concentric radii**:
  - Primary sheets & cards (`--radius-lg`): `10px`
  - Controls, inputs, buttons (`--radius-md`): `8px`
  - Recessed inner strips & tabs (`--radius-sm`): `6px`
  - Modal dialogs: `12px`; sidebar/assistant edge curvature: `12px`
- **Scrollbar gutter policy**: Reserve `overflow-y: scroll; scrollbar-gutter: stable;` **only** on `.scroller` (the OpenUI `react-grid-layout` canvas, so dragging cards never shifts grid width). Do not force dead scrollbar gutters on standard reading or list panes (`.wp-scroll`, `.jd-scroll`, `.work-scroll`).

## 5. Page-Specific Layout Constraints

### Investment Journal — Matrix ([JournalMatrix.tsx](apps/desktop/src/features/journal/JournalMatrix.tsx))

- Render the matrix **flush and edge-to-edge** beneath `.wp-bar` with zero outer rounded card frame and zero double horizontal divider.
- Align sticky left column text (`padding-left: var(--margin-x)`) with the page title above.
- Keep `.jm-targets` borderless (`background: var(--surface); border-radius: var(--radius-sm)`) with subtle internal dividers and tinted Base column.
- Selecting a cell highlights both its column header (`.jm-th-ticker.is-selected`) and date row header (`.jm-td-date.is-selected`) for immediate crosshair orientation.

### Investment Journal — Stock Detail ([StockDetailView.tsx](apps/desktop/src/features/journal/StockDetailView.tsx) & [PriceTargetChart.tsx](apps/desktop/src/features/journal/PriceTargetChart.tsx))

- **Header**: Omit decorative monogram squares. Keep back button, ticker/company title, concise status pills, and inline streamlined 4-way `.jd-dpad` without an outer bordered card wrapper.
- **Visual hierarchy (top to bottom)**:
  1. **Target Trajectory & Range (Hero)**: When a ticker has `>= 2` chronological records, plot a flat 2D SVG showing recorded anchor prices vs. stepped `--accent` Base target history and Bear–Bull band (with clickable session dots). When only 1 record exists, render a flat `6px` 1D target caliper (no rainbow gradients). Pair directly with the borderless 3-column Bear / Base / Bull strip.
  2. **Thesis & Context Sheet**: Core thesis prose (`max-width: 74ch`), optional summary pull-quote, and a single hairline dividing into a borderless 2-column grid (`History Comparison` | `Invalidation Criteria` with `2px solid var(--j-down)` left rule and review verification date). Do not duplicate target/invalidation copy in secondary boxes.
  3. **Key Catalysts**: Flat hairline-separated list rows (no cards inside cards) with compact inline action to add catalysts.
- **Pinned Verdict Footer**: Render review verdict actions (`defer`, `reopen` when abandoned, `revise`, and primary `keep`) in `.jd-verdict-footer` outside `.jd-scroll` so primary actions are never clipped on small viewports.

### OpenUI Boards & Finance Primitives ([BoardView.tsx](apps/desktop/src/features/boards/BoardView.tsx) & [finance.css](apps/desktop/src/openui/finance.css))

- Style `.openui-dashboard-card` with flat `background: var(--panel)`, `1px solid var(--hair)`, `border-radius: var(--radius-lg)`, and `box-shadow: none`.
- Keep `ValuationBand` sleek and flat (`6px` track on `--surface`, subtle `--accent` IQR tint, `1.5px` median tick, `10px` marker dot with hairline ring) and bind `--fin-up` / `--fin-down` directly to `--j-up` / `--j-down`.

### News, Methods & Settings ([NewsPage.tsx](apps/desktop/src/features/news/NewsPage.tsx), [MethodsPage.tsx](apps/desktop/src/features/methods/MethodsPage.tsx), [SettingsPage.tsx](apps/desktop/src/features/settings/SettingsPage.tsx))

- Share `.wp-page`, `PageHeader`, flush `.wp-bar`, `.wp-tab`, `SearchInput`, `Select`, `SegmentedSwitch`, `EmptyState`, and `LoadingPanel` from [Controls.tsx](apps/desktop/src/components/Controls.tsx).
- Use `--radius-lg` (`10px`) consistently across `.nf-sheet`, `.method-detail`, `.settings-group`, and `.settings-card`.

## 6. macOS Native Chrome & Responsive Rules

- **Full-Screen safe area** ([WindowChrome.tsx](apps/desktop/src/app/WindowChrome.tsx)): `.window-toolbar[data-mac="true"]` reserves `padding-left: 92px` for macOS traffic lights and automatically collapses to `16px` when `data-fullscreen="true"`.
- **Inactive window calm**: On window `blur`, set `data-inactive="true"` on toolbar (`opacity: 0.62`) and sidebar (`opacity: 0.84`) while preserving `100%` contrast on main reading content.
- **Narrow window (`580px`) guarantee**:
  - `@media (width < 680px)`: Shrink `.workspace-finder` to `144px` and hide its `<kbd>` hint to avoid colliding with traffic lights or chrome toggles.
  - `@container (max-width: 780px)`: Hide `.jd-dpad-hints` while preserving the 4-way `.jd-dpad` controls; stack detail context grids and form grids into 1 column.
  - `@container (max-width: 640px)`: Tighten horizontal margins to `16px`, make `.jm-date-range` inputs flexible, narrow sticky matrix columns (`164px` / `236px`), and keep `.jd-verdict-footer` non-clipping.

## 7. Empty, Loading, Error & Motion Restraint

- **Empty states**: Use `<EmptyState />` with a domain icon in a `42x42` `--tint` square, clear headline, concise explanation, and a single obvious primary action.
- **Loading states**: Use `<LoadingPanel />` — a quiet `2px` top accent progress bar with flat `--surface` skeleton bars (`role="status"`). Do not use heavy spinners or flashy shimmers.
- **Error banners**: Use `.jm-inline-error` (`--j-down-bg` / `--j-down`) or `.notice` (`--j-warn-bg` / `--j-warn`) with an explicit retry button.
- **Accessibility & motion**: Respect `@media (prefers-reduced-motion: reduce)` (disabling progress animations and transitions) and `@media (prefers-contrast: more)`.

## 8. Localization & Test Invariants

- Every user-facing string must remain in 100% key and `{{placeholder}}` parity between [zh-CN.ts](apps/desktop/src/lib/i18n/zh-CN.ts) and [en.ts](apps/desktop/src/lib/i18n/en.ts), and menu changes must stay bilingual in [menu.rs](apps/desktop/src-tauri/src/menu.rs).
- Preserve DOM selectors relied upon by native integration tests ([native.tsx](apps/desktop/tests/native.tsx)): `.window-toolbar`, `.openui-dashboard-card`, `.jm-cell`, `.jd-dpad`, `.jm-empty-actions`.
