#!/usr/bin/env node
// 对 check-isolation.mjs 做变异：每例注入一个「本该被抓到」的错误，
// 检查器必须变红，且报错信息里要出现预期的关键词。
//
//   node tooling/mutation-ui.mjs
//
// 为什么要这个文件：check-isolation 全绿只证明「现在没违规」，
// 不证明「违规会被抓到」。上一版它因为全文正则扫注释把正常代码打成假红 ——
// 一个会误报的检查器和一个不会报的检查器，在「绿」这件事上长得一模一样。

import { readFileSync, writeFileSync, rmSync, existsSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { execFileSync } from 'node:child_process';

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), '..');

const cases = [
  {
    id: 'M1',
    name: '生成物漂移（改源不重生成）',
    file: 'contracts/tokens.json',
    mutate: (s) => s.replace('"#FAFAF7"', '"#FAFAF6"'),
    expect: '不一致',
  },
  {
    id: 'M2',
    name: 'web 长出外部依赖',
    file: 'web/package.json',
    mutate: (s) => s.replace('"dependencies": {}', '"dependencies": { "react": "^18.0.0" }'),
    expect: 'web/package.json',
  },
  {
    id: 'M3',
    name: 'dart 用 path 依赖指向 rust',
    file: 'dart/pubspec.yaml',
    mutate: (s) => s.replace('dependencies:\n  flutter:', 'dependencies:\n  kit_err:\n    path: ../rust/kit-err\n  flutter:'),
    expect: 'path 依赖',
  },
  {
    id: 'M4',
    name: 'CSS 里硬编码色值',
    file: 'web/src/components.css',
    mutate: (s) => s + '\n.ink-illegal { color: #123456; }\n',
    expect: '硬编码色',
  },
  {
    id: 'M5',
    name: 'web 少实现一个登记过的组件',
    file: 'web/src/feedback.ts',
    mutate: (s) => s.replace('export function badge(', 'export function badgeX('),
    expect: 'web 缺',
  },
  {
    id: 'M6',
    name: 'Dart 组件层直接写死颜色',
    file: 'dart/lib/src/widgets/feedback.dart',
    mutate: (s) => s.replace("import '../theme.dart';", "import '../theme.dart';\n\nconst _illegal = Color(0xFF123456);"),
    expect: '硬编码色',
  },
  {
    id: 'M7',
    name: '组件表少登记一个（实现偷跑）',
    file: 'contracts/components.json',
    mutate: (s) => s.replace(/,\s*\{\s*"name": "Badge"[\s\S]*?\}\s*\]/, ']'),
    expect: '未登记',
  },
  {
    id: 'M8',
    name: 'Dart 源码 import 一个 TS 文件',
    file: 'dart/lib/src/widgets/layout.dart',
    mutate: (s) => s.replace("import '../theme.dart';", "import '../theme.dart';\nimport '../../web/src/index.ts';"),
    expect: '导入了 TS',
  },
  {
    id: 'M9',
    name: 'contracts 混进非数据文件',
    file: 'contracts/components.json',
    mutate: (s) => s,
    extraFile: 'contracts/sneaky.py',
    extraContent: 'print("code in contracts")\n',
    expect: '非数据文件',
  },
];

let failed = 0;
for (const c of cases) {
  const path = join(ROOT, c.file);
  const original = readFileSync(path, 'utf8');
  const extraPath = c.extraFile ? join(ROOT, c.extraFile) : null;

  try {
    writeFileSync(path, c.mutate(original), 'utf8');
    if (extraPath) writeFileSync(extraPath, c.extraContent, 'utf8');

    let out = '';
    let code = 0;
    try {
      out = execFileSync(process.execPath, [join(ROOT, 'tooling', 'check-isolation.mjs')], {
        encoding: 'utf8',
        stdio: 'pipe',
      });
    } catch (e) {
      code = e.status ?? 1;
      out = `${e.stdout ?? ''}${e.stderr ?? ''}`;
    }

    const red = code !== 0;
    const mentions = out.includes(c.expect);
    if (red && mentions) {
      const hit = out.split('\n').find((l) => l.includes(c.expect) && !l.trim().startsWith('✔')) ?? '';
      console.log(`✔ ${c.id} 变红且指对地方 — ${c.name}\n    ${hit.trim()}`);
    } else {
      failed += 1;
      console.log(`✗ ${c.id} 没被抓到 — ${c.name}（exit=${code}, 含「${c.expect}」=${mentions}）`);
      console.log(out.split('\n').map((l) => `    ${l}`).join('\n'));
    }
  } finally {
    writeFileSync(path, original, 'utf8');
    if (extraPath && existsSync(extraPath)) rmSync(extraPath);
  }
}

console.log(`\n${cases.length - failed}/${cases.length} 条变异被抓到`);
if (failed) {
  console.log('✗ 有变异没变红 —— 检查器对这类问题无效，先修检查器');
  process.exit(1);
}
console.log('✔ 每条断言都证明过能失败');
