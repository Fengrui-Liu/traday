# Traday Landing Page

The bilingual, light/dark-themed landing page for **Traday** — built with zero runtime framework dependencies, vanilla HTML/CSS/JS, `esbuild`, and a custom WebGL / Canvas 2D particle renderer.

## Highlights

- **Bilingual (`zh-Hans` / `en`)**: Automatically follows the browser locale (with `?lang=zh` / `?lang=en` query override) and offers an instant in-page language toggle backed by [`src/i18n.js`](./src/i18n.js).
- **Light & Dark Appearance**: Follows system `prefers-color-scheme` via `<meta name="color-scheme" content="light dark">` and CSS `light-dark()`, with an in-page two-state system-reverting toggle (`src/theme.js`) and synchronized WebGL + Canvas 2D particle shaders (`src/painter.js`).
- **Interactive Storytelling**: A single draggable watchlist strip beneath the opening question and follow-up (`src/wall.js`), linked dual-axis SVG boards (`src/board.js`), scroll-driven 12,300-particle transitions (`src/particles.js`, `src/scene.js`), interactive two-day journal review, and a local-first privacy section.
- **Static & Self-Contained**: Built output under `dist/` uses relative paths and embedded glyph coordinates (`src/glyphs.bin`), served from a lightweight unprivileged `nginx` container on Cloud Run (`https://traday.cloud.run/`).

## Local Development

From the repository root:

```sh
pnpm --filter traday-landing-page install --frozen-lockfile --ignore-scripts
pnpm dev:landing
```

Open [http://127.0.0.1:4173/](http://127.0.0.1:4173/) (supports `?lang=en`, `?lang=zh`, `?theme=dark`, `?theme=light`).

## Tests & Production Build

```sh
pnpm test:landing
pnpm build:landing
```

Pushing changes under `apps/landing-page/` or `assets/brand/` to `main` builds a static container image and deploys automatically to Google Cloud Run (`https://traday.cloud.run/`) via [Deploy Landing Page](../../.github/workflows/deploy-landing.yml) using GitHub Actions Workload Identity Federation (no stored keys).

## Visual & Asset Reference

See [brand-spec.md](./brand-spec.md) for color tokens, typography rules, and particle motion details. The hero uses [the shared brand lockup](../../assets/brand/brand.css). The footer pairs the small mark with a localized descriptor. The browser uses [the small SVG](../../assets/brand/brand-mark-small.svg) with a 16 and 32 px ICO fallback.

The desktop sidebar and hero use the same system sans-serif wordmark. If the lettering or tracking changes in [brand.css](../../assets/brand/brand.css), match it in [the particle generator](./scripts/export-glyphs.swift) and regenerate the closing positions on macOS from `apps/landing-page/`:

```sh
xcrun swift scripts/export-glyphs.swift src/glyphs.bin
```
