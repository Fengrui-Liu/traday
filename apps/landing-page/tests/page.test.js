import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import { stocks } from '../src/stocks.js';
import { messages } from '../src/i18n.js';

const page = readFileSync(new URL('../src/index.html', import.meta.url), 'utf8');
const css = readFileSync(new URL('../src/styles.css', import.meta.url), 'utf8');

test('the opening spread has no controls, fixed header or app preview window', () => {
  const hero = page.match(/<section class="intro"[\s\S]*?<\/section>/)?.[0];
  assert.match(hero, /class="folio"/);
  assert.doesNotMatch(hero, /<(button|a|img)\b/);
  assert.doesNotMatch(page, /<(header|nav|dialog)\b|role="dialog"|data-screen=|target="_blank"|popover/);
  assert.doesNotMatch(page, /体验示例|查看示例看板|查看(?:研究|日记)原图|播放完整演示/);
});

test('the English brand headline stays fixed while the research message is localized', () => {
  const headline = 'Trade ideas today. Track them tomorrow.';
  const hero = page.match(/<h1 id="hero-title" lang="en">([\s\S]*?)<\/h1>/)?.[1];
  assert.equal(hero?.replace(/<[^>]+>/g, '').trim(), headline);
  assert.ok(page.includes('<title>Traday · ' + headline + '</title>'));
  assert.equal(page.match(/<span class="traday-wordmark">Traday<\/span>/g)?.length, 2);
  for (const t of Object.values(messages)) {
    assert.equal(t.heroTitleLead + ' ' + t.heroTitleAccent, headline);
    assert.equal(t.title, 'Traday · ' + headline);
  }
  const zh = messages['zh-Hans'];
  assert.ok(page.includes(zh.heroLead));
  assert.ok(page.includes(zh.description));
  assert.equal(zh.heroLead, '把对话变成看板，让时间验证判断。');
  assert.equal(messages.en.heroLead, 'Build a research board in chat. Test your thesis over time.');
});

test('the Chinese copy in the static page matches the localized headings and body text', () => {
  const zh = messages['zh-Hans'];
  const localized = /<(\w+)\b[^>]*\bdata-i18n(?:-html)?="([^"]+)"[^>]*>([\s\S]*?)<\/\1\s*>/g;
  const elements = [...page.matchAll(localized)];
  assert.equal(elements.length, page.match(/data-i18n(?:-html)?=/g).length);
  for (const [, , key, value] of elements) {
    assert.equal(value.trim(), zh[key].trim(), key);
  }
  assert.ok(page.includes(zh.days[15].summary));
  assert.ok(page.includes(zh.days[15].next));
});

test('the public page and dynamic labels are free of demo captions, stock names, and implementation jargon', () => {
  const scripts = ['main', 'board', 'wall', 'stocks', 'i18n']
    .map((name) => readFileSync(new URL('../src/' + name + '.js', import.meta.url), 'utf8'))
    .join('\n');
  assert.doesNotMatch(
    page + scripts,
    /模拟数据|示例|虚构|每个点|个金色点|万美?元|节选|IBKR|目标仓位|实际仓位|OpenUI|SQLite|Tauri|\bMCP\b|美光|苹果|英伟达|微软|谷歌|亚马逊|\b(?:MU|AAPL|NVDA|MSFT|GOOGL|AMZN)\b/,
  );
  assert.doesNotMatch(page, /research\.png|data-symbol=|for Mac|Mac 上/);
  assert.doesNotMatch(messages['zh-Hans'].heroLead + messages['zh-Hans'].promptTag + messages['zh-Hans'].footerTag + messages['zh-Hans'].closingLine, /[A-Za-z]/);
  assert.match(page, /aria-controls="stocks"/);
});

test('the conviction matrix and study use the same anonymous marks as the wall', () => {
  const excerpt = page.match(/<table class="excerpt"[\s\S]*?<\/table>/)?.[0];
  assert.ok(excerpt);
  const marks = Array.from(excerpt.matchAll(/href="#([^"]+)"/g), (m) => m[1]);
  assert.deepEqual(
    marks,
    stocks.slice(0, 3).map((s) => s.mark),
  );
  assert.match(excerpt, /保守 · 基准 · 乐观/);
  assert.doesNotMatch(excerpt, /<(button|a|img)\b/);
  assert.ok(
    page.match(/<section id="research"[\s\S]*?<\/section>/)?.[0].includes('href="#' + marks[0] + '"'),
  );
});

test('SVG icons, navigation anchors and accessibility references have unique targets', () => {
  const ids = new Set();
  for (const [, id] of page.matchAll(/\sid="([^"]+)"/g)) {
    assert.ok(!ids.has(id), 'Duplicate id ' + id);
    ids.add(id);
  }
  for (const [, target] of page.matchAll(/(?:href="#|aria-controls="|aria-labelledby=")([^"]+)"/g)) {
    for (const id of target.split(/\s+/)) assert.ok(ids.has(id), 'Missing target ' + id);
  }
});

test('local connections have an inline privacy section reflecting read-only local-first boundaries', () => {
  const privacy = page.match(/<section id="privacy"[\s\S]*?<\/section>/)?.[0];
  assert.ok(privacy);
  assert.ok(page.indexOf('id="diary"') < page.indexOf(privacy));
  assert.ok(page.indexOf(privacy) < page.indexOf('id="closing"'));
  const message = privacy
    .replaceAll('&nbsp;', ' ')
    .replace(/<[^>]+>/g, '')
    .replace(/\s+/g, ' ');
  assert.match(message, /Ollama 或 LM Studio/);
  assert.match(message, /绝不连接券商账户/);
  assert.match(message, /只读方式/);
  assert.doesNotMatch(privacy, /privacyD[dt]2/);
  for (const copy of Object.values(messages)) {
    assert.equal(copy.privacyDd2, undefined);
  }
  assert.doesNotMatch(privacy, /<(?:form|iframe|dialog|button|a|input)\b/);
});

test('page supports both light/dark color-scheme and bilingual data-i18n attributes', () => {
  assert.match(page, /<meta name="color-scheme" content="light dark"\s*\/>/);
  assert.match(page, /id="theme-toggle"/);
  assert.match(page, /id="lang-toggle"/);
  assert.match(css, /color-scheme:\s*light dark/);
  assert.match(css, /light-dark\(/);
  assert.match(css, /@container\s+not\s+style\(--color-scheme:\s*dark\)/);

  for (const [, key] of page.matchAll(/data-i18n(?:-(?:html|aria|source))?="([^"]+)"/g)) {
    assert.ok(Object.hasOwn(messages['zh-Hans'], key), `Missing zh-Hans key: ${key}`);
    assert.ok(Object.hasOwn(messages.en, key), `Missing en key: ${key}`);
  }
});
