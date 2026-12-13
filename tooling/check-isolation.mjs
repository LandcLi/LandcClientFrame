#!/usr/bin/env node
// 语言隔离 + 契约对账。这个脚本是「多语言共享库」这个主张**唯一的证据来源**：
// 没有它，三份实现会各自漂移，而漂移只能靠人眼看出来。
//
//   node tooling/check-isolation.mjs
//
// 七条断言，每条都必须能失败（改动它们守护的东西时得变红）：
//   1. 生成物与 contracts 一致（不漂移）
//   2. contracts 只放数据（没有 .ts/.dart/.rs/构建文件）
//   3. rust / dart / web 三方互不依赖构建
//   4. 语言源码不跨语言 import
//   5. 组件表对账：components.json 的每个组件在 dart 与 web 都有实现，且无一多余
//   6. Web 的 CSS 不出现硬编码色值
//   7. Dart 的组件层不出现硬编码色值（token 层与 scheme 配套色白名单除外）

import { readFileSync, existsSync, readdirSync, statSync } from 'node:fs';
import { dirname, join, resolve, relative } from 'node:path';
import { fileURLToPath } from 'node:url';
import { execFileSync } from 'node:child_process';

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const results = [];
const ok = (name, detail = '') => results.push({ name, pass: true, detail });
const bad = (name, detail) => results.push({ name, pass: false, detail });

const read = (p) => readFileSync(join(ROOT, p), 'utf8');
const exists = (p) => existsSync(join(ROOT, p));

function walk(dir, exts, out = []) {
  const abs = join(ROOT, dir);
  if (!existsSync(abs)) return out;
  for (const name of readdirSync(abs)) {
    if (name === 'node_modules' || name === 'target' || name === '.dart_tool' || name === 'build') continue;
    const rel = join(dir, name);
    const st = statSync(join(ROOT, rel));
    if (st.isDirectory()) walk(rel, exts, out);
    else if (exts.some((e) => name.endsWith(e))) out.push(rel);
  }
  return out;
}

const components = JSON.parse(read('contracts/components.json')).components;
const lowerFirst = (s) => s.charAt(0).toLowerCase() + s.slice(1);

// ---- 1. 生成物不漂移 ----
try {
  execFileSync(process.execPath, [join(ROOT, 'tooling', 'gen-tokens.mjs'), '--check'], {
    stdio: 'pipe',
    encoding: 'utf8',
  });
  ok('生成物与 contracts/tokens.json 一致');
} catch (e) {
  bad('生成物与 contracts 不一致', (e.stderr || e.stdout || String(e)).trim());
}

// ---- 2. contracts 只放数据 ----
{
  const files = readdirSync(join(ROOT, 'contracts'));
  const offending = files.filter((f) => !/\.(json|md)$/i.test(f));
  if (offending.length) bad('contracts 只放数据', `出现非数据文件: ${offending.join(', ')}`);
  else ok(`contracts 只放数据（${files.length} 个文件）`);
}

// ---- 3. 三方互不依赖构建 ----
{
  const problems = [];

  const pubspec = read('dart/pubspec.yaml');
  const deps = pubspec.split(/^dev_dependencies:/m)[0].split(/^dependencies:/m)[1] ?? '';
  if (/path:\s*['"]?\.\.\//m.test(deps)) problems.push('dart/pubspec.yaml 用 path 依赖指向上级（跨语言绑构建）');
  if (/^\s*rust_lib_/m.test(deps)) problems.push('dart/pubspec.yaml 依赖了 rust 侧包');

  const pkg = JSON.parse(read('web/package.json'));
  const webDeps = { ...(pkg.dependencies ?? {}), ...(pkg.devDependencies ?? {}) };
  const localDeps = Object.entries(webDeps).filter(([, v]) => /^(file:|link:|\.\.)/.test(String(v)));
  if (localDeps.length) problems.push(`web/package.json 有本地路径依赖: ${localDeps.map(([k]) => k).join(', ')}`);
  if (Object.keys(webDeps).length) problems.push(`web/package.json 不该有依赖: ${Object.keys(webDeps).join(', ')}`);

  const rustToml = read('rust/Cargo.toml');
  if (/members\s*=\s*\[[^\]]*(dart|web)/s.test(rustToml)) problems.push('rust/Cargo.toml 的 workspace 含 dart/web');

  if (problems.length) bad('三方互不依赖构建', problems.join('；'));
  else ok('三方互不依赖构建（dart 无 path 上级、web 零依赖、rust workspace 不含 UI 语言）');
}

// ---- 4. 语言源码不跨语言 import ----
{
  const problems = [];
  // 只看 import/export 的目标路径。注释里提一句别的语言的文件名不算引用 ——
  // 上一版按全文正则扫，被生成物头注释里的 "gen-tokens.mjs" 打成假红。
  const targets = (src) =>
    [...src.matchAll(/(?:^|\n)\s*(?:import|export)\b[^;\n]*?['"]([^'"]+)['"]/g)].map((m) => m[1]);

  for (const f of walk('dart', ['.dart'])) {
    for (const t of targets(read(f))) {
      if (/\.(ts|tsx|js|mjs|cjs)$/.test(t)) problems.push(`${f} 导入了 TS/JS: ${t}`);
      if (t.includes('contracts/')) problems.push(`${f} 直接读 contracts: ${t}`);
      if (/\.\.\/(rust|web)\//.test(t)) problems.push(`${f} 跨语言相对导入: ${t}`);
    }
  }
  for (const f of walk('web', ['.ts', '.mjs', '.js'])) {
    for (const t of targets(read(f))) {
      if (/\.dart$/.test(t)) problems.push(`${f} 导入了 Dart: ${t}`);
      if (t.includes('contracts/')) problems.push(`${f} 直接读 contracts: ${t}`);
      if (/\.\.\/(dart|rust)\//.test(t)) problems.push(`${f} 跨语言相对导入: ${t}`);
    }
  }

  if (problems.length) bad('语言源码不跨语言引用', problems.join('；'));
  else ok('语言源码不跨语言引用（只经生成物，不直接读 contracts）');
}

// ---- 5. 组件表对账 ----
{
  const dartSrc = walk('dart/lib', ['.dart']).map(read).join('\n');
  const webSrc = walk('web/src', ['.ts']).map(read).join('\n');
  const missingDart = [];
  const missingWeb = [];
  for (const c of components) {
    if (!new RegExp(`class\\s+Ink${c.name}\\b`).test(dartSrc)) missingDart.push(c.name);
    const fn = new RegExp(`export\\s+function\\s+${lowerFirst(c.name)}\\s*\\(`);
    if (!fn.test(webSrc)) missingWeb.push(`export function ${lowerFirst(c.name)}(${c.name})`);
  }

  // 反向：代码里有、表里没有 = 偷偷长出来的组件
  const declaredDart = new Set(components.map((c) => `Ink${c.name}`));
  const extraDart = [...dartSrc.matchAll(/class\s+(Ink[A-Za-z]+)\s+extends\s+StatelessWidget/g)]
    .map((m) => m[1])
    .filter((n) => !declaredDart.has(n));

  const problems = [];
  if (missingDart.length) problems.push(`dart 缺: ${missingDart.join(', ')}`);
  if (missingWeb.length) problems.push(`web 缺: ${missingWeb.join(', ')}`);
  if (extraDart.length) problems.push(`dart 多出未登记组件: ${extraDart.join(', ')}`);

  if (problems.length) bad('组件表对账失败', problems.join('；'));
  else ok(`组件表对账通过（${components.length} 个组件，两种语言齐）`);
}

// ---- 6. Web CSS 无硬编码色 ----
{
  const problems = [];
  for (const f of walk('web/src', ['.css'])) {
    if (f.endsWith('tokens.css')) continue; // 生成物，色值本来就该在这
    const hex = read(f).match(/#[0-9a-fA-F]{3,8}\b/g) ?? [];
    if (hex.length) problems.push(`${f}: ${[...new Set(hex)].join(', ')}`);
    const rgb = read(f).match(/\brgba?\(/g) ?? [];
    if (rgb.length) problems.push(`${f}: rgba() 直写值`);
  }
  if (problems.length) bad('Web CSS 有硬编码色', problems.join('；'));
  else ok('Web CSS 无硬编码色（色只来自 tokens.css）');
}

// ---- 7. Dart 组件层无硬编码色 ----
{
  const ALLOW = new Set(['0xFFFFFFFF', '0xFF000000']);
  const problems = [];
  for (const f of walk('dart/lib/src/widgets', ['.dart'])) {
    for (const m of read(f).matchAll(/0x([0-9A-Fa-f]{8})/g)) {
      const lit = `0x${m[1].toUpperCase()}`;
      if (!ALLOW.has(lit)) problems.push(`${f}: ${lit}`);
    }
    if (/Colors\.(?!transparent|white\b|black\b)[a-z]+/.test(read(f))) {
      problems.push(`${f}: 使用了 Material 调色板色（只能走 InkTheme 语义色）`);
    }
  }
  if (problems.length) bad('Dart 组件层有硬编码色', problems.join('；'));
  else ok('Dart 组件层无硬编码色（只走 InkTheme / InkTokens）');
}

// ---- 汇总 ----
let fail = 0;
for (const r of results) {
  if (r.pass) console.log(`✔ ${r.name}${r.detail ? ` — ${r.detail}` : ''}`);
  else {
    fail += 1;
    console.log(`✗ ${r.name}`);
    console.log(`  ${r.detail}`);
  }
}
console.log(`\n${results.length - fail}/${results.length} 通过`);
if (fail) {
  console.log('\n✗ 隔离/对账检查未通过');
  process.exit(1);
}
console.log('✔ 多语言隔离与契约对账全部通过');
