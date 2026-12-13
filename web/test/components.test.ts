import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

import { badge, emptyState, fieldRow, listTile, sectionHeader, statusDot, surface, toolbar } from '../src/index.ts';

const HERE = dirname(fileURLToPath(import.meta.url));
const ROOT = join(HERE, '..');

/** 取根 class（spec 一定是对象）。 */
function rootClass(spec: unknown): string {
  assert.equal(typeof spec, 'object');
  const s = spec as { class?: string };
  assert.ok(s.class, '组件必须给出根 class');
  return s.class;
}

test('Surface 三个变体', () => {
  assert.equal(rootClass(surface({ text: 'a' })), 'ink-surface');
  assert.match(rootClass(surface({ text: 'a', selected: true })), /\bis-selected\b/);
  assert.match(rootClass(surface({ text: 'a', flat: true })), /\bis-flat\b/);
});

test('ListTile：标题必填，副标题可选，三个变体独立', () => {
  const bare = listTile({ title: '标题' }) as { children: unknown[] };
  assert.equal(rootClass(bare), 'ink-tile');

  const withSub = listTile({ title: '标题', subtitle: '副标题' });
  const flat = JSON.stringify(withSub);
  assert.match(flat, /ink-tile-sub/);
  assert.match(flat, /副标题/);

  assert.doesNotMatch(JSON.stringify(bare), /ink-tile-sub/);

  assert.match(rootClass(listTile({ title: 't', selected: true })), /\bis-selected\b/);
  assert.match(rootClass(listTile({ title: 't', disabled: true })), /\bis-disabled\b/);
  assert.match(rootClass(listTile({ title: 't', dense: true })), /\bis-dense\b/);
});

test('ListTile 的 selected 与 Surface 的 selected 同一形态（都走 is-selected）', () => {
  assert.match(rootClass(surface({ text: 'x', selected: true })), /\bis-selected\b/);
  assert.match(rootClass(listTile({ title: 'x', selected: true })), /\bis-selected\b/);
});

test('EmptyState：标题必现，hint/icon 可选', () => {
  const s = JSON.stringify(emptyState({ title: '空空如也' }));
  assert.match(s, /ink-empty/);
  assert.match(s, /空空如也/);
  assert.doesNotMatch(s, /ink-empty-hint/);

  const full = JSON.stringify(emptyState({ title: 't', hint: 'h', icon: '□' }));
  assert.match(full, /ink-empty-hint/);
  assert.match(full, /ink-empty-icon/);
  assert.match(rootClass(emptyState({ title: 't', compact: true })), /\bis-compact\b/);
});

test('SectionHeader：action 可选，sticky 只加 class', () => {
  const bare = JSON.stringify(sectionHeader({ title: '分组' }));
  assert.match(bare, /ink-section-title/);
  assert.doesNotMatch(bare, /ink-section-action/);
  assert.match(rootClass(sectionHeader({ title: 'g', sticky: true })), /\bis-sticky\b/);
});

test('FieldRow：stacked 变体', () => {
  const s = JSON.stringify(fieldRow({ label: '路径', value: '/a/b' }));
  assert.match(s, /ink-field-label/);
  assert.match(s, /ink-field-value/);
  assert.match(rootClass(fieldRow({ label: 'l', value: 'v', stacked: true })), /\bis-stacked\b/);
});

test('StatusDot：四种语义各一个 class，不接任意色', () => {
  for (const tone of ['neutral', 'success', 'warn', 'danger'] as const) {
    assert.match(rootClass(statusDot({ status: tone })), new RegExp(`\\bis-${tone}\\b`));
  }
  const withLabel = JSON.stringify(statusDot({ status: 'danger', label: '逾期' }));
  assert.match(withLabel, /ink-dot-label/);
  assert.match(withLabel, /逾期/);
});

test('Badge：三种 tone，默认 neutral', () => {
  assert.match(rootClass(badge({ label: '3' })), /\bis-neutral\b/);
  assert.match(rootClass(badge({ label: '3', tone: 'accent' })), /\bis-accent\b/);
  assert.match(rootClass(badge({ label: '3', tone: 'danger' })), /\bis-danger\b/);
});

test('Toolbar：标题与操作区都在，bordered 只加 class', () => {
  const s = JSON.stringify(toolbar({ title: '标题', actions: [{ tag: 'button', text: '新建' }] }));
  assert.match(s, /ink-toolbar-title/);
  assert.match(s, /ink-toolbar-action/);
  assert.match(s, /新建/);
  assert.match(rootClass(toolbar({ title: 't', bordered: true })), /\bis-bordered\b/);
});

test('components.css 不出现十六进制色值（色只能来自 tokens.css）', () => {
  const css = readFileSync(join(ROOT, 'src', 'components.css'), 'utf8');
  const hex = css.match(/#[0-9a-fA-F]{3,8}\b/g) ?? [];
  assert.deepEqual(hex, [], `出现硬编码色值: ${hex.join(', ')}`);
  assert.match(css, /var\(--ink-panel\)/, '至少应有一个 token 变量被使用');
});

test('tokens.css 由生成器产出，含浅深两套', () => {
  const css = readFileSync(join(ROOT, 'src', 'tokens.css'), 'utf8');
  assert.match(css, /--ink-bg:\s*#FAFAF7/);
  assert.match(css, /prefers-color-scheme:\s*dark/);
  assert.match(css, /--ink-bg:\s*#17191B/);
  assert.match(css, /--ink-body-height:\s*1\.65/, '行高不能被取整');
});
