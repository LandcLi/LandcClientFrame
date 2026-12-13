import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

import { button, textField } from '../src/index.ts';

const HERE = dirname(fileURLToPath(import.meta.url));
const ROOT = join(HERE, '..');

const rootClass = (spec: unknown): string => {
  assert.equal(typeof spec, 'object');
  const s = spec as { class?: string };
  assert.ok(s.class, '组件必须给出根 class');
  return s.class;
};

test('Button：默认不带任何 is-* 变体类', () => {
  const c = rootClass(button({ label: '启动' }));
  assert.equal(c, 'ink-button');
  assert.doesNotMatch(c, /is-plain/, 'plain 是「无强调」，不该落成一个 CSS 类');
});

test('Button 四个语气各自只加一个类', () => {
  for (const v of ['primary', 'danger', 'ghost'] as const) {
    const c = rootClass(button({ label: 'x', variant: v }));
    assert.match(c, new RegExp(`\\bis-${v}\\b`));
    // 不能同时带上别人的类
    for (const other of ['primary', 'danger', 'ghost'].filter((o) => o !== v)) {
      assert.doesNotMatch(c, new RegExp(`\\bis-${other}\\b`), `${v} 不该带 is-${other}`);
    }
  }
});

test('Button：disabled 既要有 disabled 属性也要有 is-disabled 类', () => {
  const spec = button({ label: '停用', disabled: true }) as {
    class: string;
    attrs: Record<string, string>;
  };
  assert.match(spec.class, /\bis-disabled\b/);
  assert.ok('disabled' in spec.attrs, '必须是真按钮的 disabled，不能只靠样式');
});

test('Button：small 只改尺寸不改语气', () => {
  const c = rootClass(button({ label: 'x', small: true, variant: 'danger' }));
  assert.match(c, /\bis-small\b/);
  assert.match(c, /\bis-danger\b/);
});

test('Button 是 button 元素且 type=button（避免在表单里变成提交）', () => {
  const spec = button({ label: 'x' }) as { tag: string; attrs: Record<string, string> };
  assert.equal(spec.tag, 'button');
  assert.equal(spec.attrs.type, 'button');
});

test('TextField：class 与 placeholder 落到 attrs', () => {
  const spec = textField({ placeholder: '端点 id' }) as {
    tag: string;
    class: string;
    attrs: Record<string, string>;
  };
  assert.equal(spec.tag, 'input');
  assert.equal(spec.class, 'ink-input');
  assert.equal(spec.attrs.placeholder, '端点 id');
  assert.equal(spec.attrs.type, 'text');
});

test('TextField：disabled 同时给属性和类', () => {
  const spec = textField({ disabled: true }) as {
    class: string;
    attrs: Record<string, string>;
  };
  assert.match(spec.class, /\bis-disabled\b/);
  assert.ok('disabled' in spec.attrs);
});

test('tokens.css 的字重不带单位', () => {
  // 曾经生成成 `--ink-weight-semibold: 600px`：`font-weight: 600px` 是无效声明，
  // 浏览器静默忽略 → components.css 里 5 处 var(--ink-weight-*) 全部退化。
  // 这条断言就是钉住那个 bug，别再回来。
  const css = readFileSync(join(ROOT, 'src', 'tokens.css'), 'utf8');
  const bad = css.match(/--ink-weight-[a-z]+:\s*[\d.]+(px|em|rem)/g) ?? [];
  assert.deepEqual(bad, [], `字重不能带单位: ${bad.join(', ')}`);
  assert.match(css, /--ink-weight-semibold:\s*600;/);
});
