#!/usr/bin/env node
// 消费方对账：凡是「自己写了一份 token 表」的地方，必须和 contracts/tokens.json 同值。
//
//   node tooling/check-consumers.mjs
//
// 为什么这条要由 LandcClientFrame 出：本仓的主张是「一端改色、两端同值」。
// 只要还有消费方自己维护一份表，这个主张就只是在纸面上成立 ——
// 2026-12-06 实测过：两份 app_tokens.dart 都注释着「唯一色源」，浅色 7 项全不同。
//
// 消费方不存在时跳过（本仓可以被单独 clone，兄弟仓不一定在）。

import { readFileSync, existsSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const REPOS = resolve(ROOT, '..');
const tokens = JSON.parse(readFileSync(join(ROOT, 'contracts', 'tokens.json'), 'utf8'));

let fail = 0;
const ok = (m) => console.log(`✔ ${m}`);
const bad = (m, d) => {
  fail += 1;
  console.log(`✗ ${m}\n  ${d}`);
};
const skip = (m) => console.log(`- ${m}（不存在，跳过）`);

// CSS 变量名 → contracts 里的键
const CSS_TO_KEY = {
  bg: 'bg',
  panel: 'panel',
  line: 'line',
  text: 'text',
  muted: 'muted',
  accent: 'accent',
  'accent-soft': 'accentSoft',
  danger: 'danger',
  favorite: 'favorite',
  success: 'success',
  warn: 'warn',
};

function parseRootBlocks(html) {
  const lightM = html.match(/:root\s*\{([\s\S]*?)\}/);
  const darkIdx = html.search(/prefers-color-scheme:\s*dark/);
  const darkM = darkIdx >= 0 ? html.slice(darkIdx).match(/:root\s*\{([\s\S]*?)\}/) : null;
  const decls = (block) => {
    const map = {};
    for (const m of block.matchAll(/--([a-z-]+)\s*:\s*([^;]+);/g)) map[m[1]] = m[2].trim();
    return map;
  };
  return { light: lightM ? decls(lightM[1]) : {}, dark: darkM ? decls(darkM[1]) : {} };
}

// ---- LandcNote 桌面端（单文件 HTML，不参与构建，只靠断言不漂移）----
{
  const p = join(REPOS, 'LandcNote', 'desktop', 'ui', 'index.html');
  if (!existsSync(p)) skip('LandcNote 桌面端 :root');
  else {
    const { light, dark } = parseRootBlocks(readFileSync(p, 'utf8'));
    const diffs = [];
    for (const [cssName, key] of Object.entries(CSS_TO_KEY)) {
      const wantL = tokens.palette.light[key];
      const wantD = tokens.palette.dark[key];
      if (!light[cssName]) diffs.push(`浅色缺 --${cssName}`);
      else if (light[cssName].toUpperCase() !== wantL.toUpperCase()) {
        diffs.push(`浅色 --${cssName}: 页面 ${light[cssName]} ≠ contracts ${wantL}`);
      }
      if (!dark[cssName]) diffs.push(`深色缺 --${cssName}`);
      else if (dark[cssName].toUpperCase() !== wantD.toUpperCase()) {
        diffs.push(`深色 --${cssName}: 页面 ${dark[cssName]} ≠ contracts ${wantD}`);
      }
    }
    if (diffs.length) bad('LandcNote 桌面端 :root 与 contracts 不一致', diffs.join('；'));
    else ok(`LandcNote 桌面端 :root 与 contracts 同值（${Object.keys(CSS_TO_KEY).length} 项 × 2 模式）`);
  }
}

// ---- LandcNote Flutter（已经转发到 landc_kit_ui，检查它没有再自己写色值）----
{
  const p = join(REPOS, 'LandcNote', 'lib', 'app', 'theme', 'app_tokens.dart');
  if (!existsSync(p)) skip('LandcNote Flutter app_tokens.dart');
  else {
    const src = readFileSync(p, 'utf8');
    const hex = src.match(/0x[0-9A-Fa-f]{8}/g) ?? [];
    if (hex.length) {
      bad('LandcNote app_tokens.dart 又出现硬编码色', `${[...new Set(hex)].join(', ')} —— 应只转发 InkTokens`);
    } else if (!src.includes('landc_kit_ui')) {
      bad('LandcNote app_tokens.dart 没有走共享层', '既没硬编码色，也没引用 landc_kit_ui —— 实现可能藏在别处');
    } else {
      ok('LandcNote Flutter app_tokens.dart 只转发，无自带色值');
    }
  }
}

// ---- LandcXiAnHost 桌面端（React + vite，CSS 不参与跨仓构建）----
// 它原来是另一套设计语言（蓝色 #4f6bff），2026-12-12 换成水墨。
// 走和 Note 桌面同样的路子：**不做构建期跨仓依赖**，自己留一份 :root，靠断言锁值。
// 两件事都查：① 11 项 × 2 模式与 contracts 同值；② 除 :root 之外不许再有裸色值 ——
// 否则"改一个色只改 contracts"这句话在它身上就是假的。
{
  const p = join(REPOS, 'LandcXiAnHost', 'host-tauri', 'src', 'styles.css');
  if (!existsSync(p)) skip('LandcXiAnHost styles.css');
  else {
    const src = readFileSync(p, 'utf8');
    const { light, dark } = parseRootBlocks(src);
    const diffs = [];
    for (const [cssName, key] of Object.entries(CSS_TO_KEY)) {
      const wantL = tokens.palette.light[key];
      const wantD = tokens.palette.dark[key];
      if (!light[cssName]) diffs.push(`浅色缺 --${cssName}`);
      else if (light[cssName].toUpperCase() !== wantL.toUpperCase()) {
        diffs.push(`浅色 --${cssName}: 页面 ${light[cssName]} ≠ contracts ${wantL}`);
      }
      if (!dark[cssName]) diffs.push(`深色缺 --${cssName}`);
      else if (dark[cssName].toUpperCase() !== wantD.toUpperCase()) {
        diffs.push(`深色 --${cssName}: 页面 ${dark[cssName]} ≠ contracts ${wantD}`);
      }
    }
    if (diffs.length) bad('LandcXiAnHost styles.css :root 与 contracts 不一致', diffs.join('；'));
    else ok(`LandcXiAnHost styles.css :root 与 contracts 同值（${Object.keys(CSS_TO_KEY).length} 项 × 2 模式）`);

    // 裸色值检查：只扫声明，不扫注释（注释里写色值不该被当成违规，也不该被当成合规）
    const stripped = src
      .replace(/\/\*[\s\S]*?\*\//g, '')
      .replace(/:root\s*\{[\s\S]*?\}/g, '');
    const strayHex = [...new Set(stripped.match(/#[0-9a-fA-F]{3,8}\b/g) ?? [])];
    const strayRgb = [...new Set(stripped.match(/rgba?\([^)]*\)/g) ?? [])].filter(
      (s) => !/rgba\(16,\s*24,\s*40/.test(s), // 阴影是尺度的一部分，允许
    );
    if (strayHex.length) {
      bad('LandcXiAnHost styles.css 出现 :root 之外的裸色值', `${strayHex.join(', ')} —— 应改走 var(--token)`);
    }
    if (strayRgb.length) {
      bad('LandcXiAnHost styles.css 出现 :root 之外的裸 rgba', `${strayRgb.join(', ')} —— 叠加层用 color-mix`);
    }
    // 旧设计语言的变量名：这些从来没定义过（历史 bug），回来一个就是回退
    const deadVars = [...new Set(src.match(/var\(--(accent-blue|bg-secondary|bg-tertiary|border-primary|bg-app|bg-card|bg-hover|bg-sidebar|text-primary|text-secondary|text-tertiary|text-on-dark|text-on-dark-muted|border|border-dark)\b/g) ?? [])];
    if (deadVars.length) {
      bad('LandcXiAnHost styles.css 引用了换主题前的旧变量', `${deadVars.join(', ')} —— 其中四个在旧文件里从未定义过`);
    }
    if (!strayHex.length && !strayRgb.length && !deadVars.length) {
      ok('LandcXiAnHost styles.css 除 :root 外无裸色值、无旧变量');
    }
  }
}

// ---- LandcBookmark 移动端（同一份历史文件，用于证明交集）----
{
  const p = join(REPOS, 'LandcBookmark', 'mobile', 'lib', 'app', 'theme', 'app_tokens.dart');
  if (!existsSync(p)) skip('LandcBookmark app_tokens.dart');
  else {
    const src = readFileSync(p, 'utf8');
    const hex = [...new Set(src.match(/0x[0-9A-Fa-f]{8}/g) ?? [])];
    if (!hex.length) ok('LandcBookmark app_tokens.dart 无自带色值');
    else {
      // 这个消费方还没迁；只报事实，不算失败 —— 它是私有验证仓，迁移排在主产品之后。
      console.log(`! LandcBookmark app_tokens.dart 仍自带 ${hex.length} 个色值（未迁移，验证仓，非失败）`);
    }
  }
}

if (fail) {
  console.log(`\n✗ ${fail} 处消费方与 contracts 不一致`);
  process.exit(1);
}
console.log('\n✔ 消费方对账通过');
