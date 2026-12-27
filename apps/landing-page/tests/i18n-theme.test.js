import assert from 'node:assert/strict';
import test from 'node:test';
import {
  formatBoardValueText,
  formatCashPhrase,
  formatCashReading,
  formatDateline,
  formatPickDayAria,
  formatStockAria,
  formatStudyAria,
  messages,
  normalizeLang,
  resolveInitialLang,
} from '../src/i18n.js';
import { nextThemeState } from '../src/theme.js';

function flatKeys(obj, prefix = '') {
  const keys = [];
  for (const [k, v] of Object.entries(obj)) {
    const path = prefix ? `${prefix}.${k}` : k;
    if (v && typeof v === 'object') keys.push(...flatKeys(v, path));
    else keys.push(path);
  }
  return keys.sort();
}

test('zh-Hans and en dictionaries have 100% key parity and non-empty strings', () => {
  const zhKeys = flatKeys(messages['zh-Hans']);
  const enKeys = flatKeys(messages.en);
  assert.deepEqual(enKeys, zhKeys);

  for (const locale of ['zh-Hans', 'en']) {
    for (const key of zhKeys) {
      const value = key.split('.').reduce((acc, part) => acc[part], messages[locale]);
      assert.equal(typeof value, 'string', `${locale}.${key} must be a string`);
      assert.ok(value.trim().length > 0, `${locale}.${key} must not be empty`);
    }
  }
});

test('language resolution prioritizes URL query, then storage, then browser language', () => {
  assert.equal(normalizeLang('en-US'), 'en');
  assert.equal(normalizeLang('zh-CN'), 'zh-Hans');
  assert.equal(normalizeLang('fr-FR'), null);

  assert.equal(
    resolveInitialLang({ search: '?lang=en', stored: 'zh-Hans', navigatorLang: 'zh-CN' }),
    'en',
  );
  assert.equal(
    resolveInitialLang({ search: '', stored: 'en', navigatorLang: 'zh-CN' }),
    'en',
  );
  assert.equal(
    resolveInitialLang({ search: '', stored: null, navigatorLang: 'zh-TW' }),
    'zh-Hans',
  );
  assert.equal(
    resolveInitialLang({ search: '', stored: null, navigatorLang: 'en-GB' }),
    'en',
  );
});

test('cash readings convert accurately between hundred-millions (zh-Hans) and billions (en)', () => {
  assert.equal(formatCashReading(12.3, 'zh-Hans'), '12.3');
  assert.equal(formatCashReading(9.8, 'zh-Hans'), '9.8');
  assert.equal(formatCashReading(12.3, 'en'), '1.23');
  assert.equal(formatCashReading(9.8, 'en'), '0.98');
  assert.equal(formatCashReading(231, 'en'), '23.1');
  assert.equal(formatCashReading(-8.2, 'en'), '-0.82');

  assert.equal(formatCashPhrase(9.8, 'zh-Hans'), '自由现金流 9.8 亿美元');
  assert.equal(formatCashPhrase(9.8, 'en'), 'Free cash flow $0.98B');

  assert.match(
    formatBoardValueText({
      period: '2026 Q3',
      margin: 40.6,
      cash: 9.8,
      source: 'Cash Flow Reconciliation',
      lang: 'en',
    }),
    /2026 Q3 gross margin 40\.6%, free cash flow \$0\.98B/,
  );
  assert.match(
    formatStockAria({ index: 0, price: 126.4, change: 2.3, lang: 'en' }),
    /Watchlist company 1, \$126\.40, up 2\.30%/,
  );
  assert.match(
    formatStudyAria({
      step: 0,
      quarter: 1,
      day: 15,
      margin: 40.6,
      cash: 9.8,
      target: 'Bear $100 · Base $132 · Bull $158',
      lang: 'en',
    }),
    /Current quarter gross margin 40\.6%, free cash flow \$0\.98b/,
  );
  assert.equal(
    formatDateline('Bear $100 · Base $132 · Bull $158', 'v2', 'en'),
    'Bear $100 · Base $132 · Bull $158 · v2',
  );
  assert.equal(formatPickDayAria(14, 'en'), 'Open journal for December 14');
});

test('two-state theme toggle stores divergence and reverts cleanly to system preference', () => {
  // System is light: toggling switches to dark and stores "dark"
  assert.deepEqual(nextThemeState('light', 'light'), {
    stored: 'dark',
    meta: 'dark',
    resolved: 'dark',
  });
  // While rendered dark and system is light: toggling reverts to light and clears storage
  assert.deepEqual(nextThemeState('dark', 'light'), {
    stored: null,
    meta: 'light dark',
    resolved: 'light',
  });
  // System is dark: toggling switches to light and stores "light"
  assert.deepEqual(nextThemeState('dark', 'dark'), {
    stored: 'light',
    meta: 'light',
    resolved: 'light',
  });
  // While rendered light and system is dark: toggling reverts to dark and clears storage
  assert.deepEqual(nextThemeState('light', 'dark'), {
    stored: null,
    meta: 'light dark',
    resolved: 'dark',
  });
});
