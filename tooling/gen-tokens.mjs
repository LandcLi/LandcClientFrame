#!/usr/bin/env node
// contracts/tokens.json → 各语言生成物（单向）。
//
//   node tooling/gen-tokens.mjs           写盘
//   node tooling/gen-tokens.mjs --check   只比对，漂移则 exit 1
//
// 生成物禁止手改：改色改尺度只改 contracts/tokens.json。

import { readFileSync, writeFileSync, existsSync, mkdirSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const SRC = join(ROOT, 'contracts', 'tokens.json');

const camelToKebab = (s) => s.replace(/([a-z0-9])([A-Z])/g, '$1-$2').toLowerCase();
const cap = (s) => s.charAt(0).toUpperCase() + s.slice(1);
const hexToDart = (hex) => 'Color(0xFF' + hex.replace('#', '').toUpperCase() + ')';
// Dart 的 double 字面量：整数必须带 .0，小数必须原样保留（1.65 不能被截成 1.6）
const dartNum = (v) => (Number.isInteger(v) ? `${v}.0` : String(v));

const tokens = JSON.parse(readFileSync(SRC, 'utf8'));
const names = Object.keys(tokens.palette.light);
const darkNames = Object.keys(tokens.palette.dark);

// 两种模式的键必须完全一致，否则生成出来的类会缺一半
const missing = names.filter((n) => !darkNames.includes(n)).concat(darkNames.filter((n) => !names.includes(n)));
if (missing.length) {
  console.error(`✗ tokens.json 浅深色键不一致: ${missing.join(', ')}`);
  process.exit(1);
}

// 色值必须是 6 位 hex，防止生成出 Color(0x#FFF) 这种残废字面量
for (const mode of ['light', 'dark']) {
  for (const [k, v] of Object.entries(tokens.palette[mode])) {
    if (!/^#[0-9a-fA-F]{6}$/.test(v)) {
      console.error(`✗ ${mode}.${k} 不是 6 位 hex: ${v}`);
      process.exit(1);
    }
  }
}

const HEADER = `// GENERATED — 不要手改。
// 源: contracts/tokens.json  ·  生成: tooling/gen-tokens.mjs
// 改色/改尺度只改源文件，然后 node tooling/gen-tokens.mjs
`;

function dartFile() {
  const L = [];
  L.push(HEADER);
  L.push(`import 'package:flutter/material.dart';`);
  L.push('');
  L.push(`/// 水墨丹青语义 token —— 三个 Flutter 端共用的唯一色源。`);
  L.push(`///`);
  L.push(`/// 与 web/src/tokens.css 同源同名同值（都从 contracts/tokens.json 生成）。`);
  L.push(`/// 应用侧不要硬编码颜色；要新色先加进 contracts。`);
  L.push(`abstract final class InkTokens {`);
  for (const [group, label, prefix] of [
    ['light', '浅色 · 宣纸', 'light'],
    ['dark', '深色 · 夜墨', 'dark'],
  ]) {
    L.push(`  // ${label}`);
    for (const name of names) {
      L.push(`  static const ${prefix}${cap(name)} = ${hexToDart(tokens.palette[group][name])};`);
    }
    L.push('');
  }
  L.push(`  // 尺度`);
  for (const [k, v] of Object.entries(tokens.scale)) {
    L.push(`  static const ${k} = ${dartNum(v)};`);
  }
  L.push('');
  L.push(`  // 排版`);
  for (const [k, v] of Object.entries(tokens.type)) {
    L.push(`  static const ${k} = ${dartNum(v)};`);
  }
  L.push(`}`);
  L.push('');
  return L.join('\n');
}

function cssFile() {
  const L = [];
  L.push(`/* GENERATED — 不要手改。`);
  L.push(` * 源: contracts/tokens.json  ·  生成: tooling/gen-tokens.mjs`);
  L.push(` * 与 dart/lib/src/tokens.g.dart 同源同名同值。`);
  L.push(` */`);
  L.push('');
  L.push(`:root {`);
  for (const name of names) L.push(`  --ink-${camelToKebab(name)}: ${tokens.palette.light[name]};`);
  L.push('');
  for (const [k, v] of Object.entries(tokens.scale)) {
    L.push(`  --ink-${camelToKebab(k)}: ${v === 999 ? '999px' : v + 'px'};`);
  }
  L.push('');
  for (const [k, v] of Object.entries(tokens.type)) {
    // weight 不能带 px：`font-weight: 600px` 是无效声明，浏览器静默忽略 →
    // 所有用 var(--ink-weight-semibold) 的地方退化成常规字重。
    // 这个 bug 活了一轮（components.css 5 处在用），因为"标题不够粗"没人会当成 bug。
    const unit = /height|weight/i.test(k) ? '' : 'px';
    L.push(`  --ink-${camelToKebab(k)}: ${v}${unit};`);
  }
  L.push(`}`);
  L.push('');
  L.push(`@media (prefers-color-scheme: dark) {`);
  L.push(`  :root {`);
  for (const name of names) L.push(`    --ink-${camelToKebab(name)}: ${tokens.palette.dark[name]};`);
  L.push(`  }`);
  L.push(`}`);
  L.push('');
  return L.join('\n');
}

const outputs = [
  [join(ROOT, 'dart', 'lib', 'src', 'tokens.g.dart'), dartFile()],
  [join(ROOT, 'web', 'src', 'tokens.css'), cssFile()],
];

const check = process.argv.includes('--check');
let drift = 0;
for (const [path, content] of outputs) {
  const rel = path.slice(ROOT.length + 1);
  const current = existsSync(path) ? readFileSync(path, 'utf8') : null;
  if (current === content) {
    console.log(`= ${rel} 已最新`);
    continue;
  }
  if (check) {
    console.error(`✗ ${rel} 与 contracts/tokens.json 不一致（手改过或没重新生成）`);
    drift += 1;
    continue;
  }
  mkdirSync(dirname(path), { recursive: true });
  writeFileSync(path, content, 'utf8');
  console.log(`${current === null ? '+' : '~'} ${rel}`);
}

if (check && drift > 0) {
  console.error(`\n✗ ${drift} 个生成物漂移。跑 node tooling/gen-tokens.mjs 重新生成。`);
  process.exit(1);
}
if (check) console.log('✔ 生成物与 contracts 一致');
