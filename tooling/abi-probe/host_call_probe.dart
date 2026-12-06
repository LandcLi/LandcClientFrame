// Dart 能不能当 ABI v3 的**宿主**？
//
// 甲方 2026-12-06 拍定：移动端用 Flutter、两端 UI 分开、核心 Rust。那么移动端宿主
// 就是 Flutter 壳，`host_call` 的实现必须落在 Dart 里。
//
// `LandcXiAnHost` 的 `host_call_fn`（host_api.rs:112）长相是：
//
//     unsafe extern "C" fn(ctx, method, params, out, out_len) -> usize
//
// 最后两个参数是关键：**宿主往插件给的 buffer 里写 JSON，返回写进去的字节数**。
// 这不是「返回一个 int」，是「往一块裸内存里写并自己报告长度」。
//
// 前面的 ffi_probe.dart 只验了「Dart 返回 int」与「Dart 读 Rust 传的字符串」，
// **没验写**。这个脚本专门补那一块。
//
// 跑法：dart run host_call_probe.dart

import 'dart:convert';
import 'dart:ffi';
import 'dart:io';

final DynamicLibrary _ucrt = DynamicLibrary.open('ucrtbase.dll');
final Pointer<Uint8> Function(int) _malloc =
    _ucrt.lookupFunction<Pointer<Uint8> Function(IntPtr), Pointer<Uint8> Function(int)>('malloc');
final void Function(Pointer<Uint8>) _free =
    _ucrt.lookupFunction<Void Function(Pointer<Uint8>), void Function(Pointer<Uint8>)>('free');

Pointer<Uint8> toCString(String s) {
  final bytes = utf8.encode(s);
  final p = _malloc(bytes.length + 1);
  p.asTypedList(bytes.length + 1)
    ..setRange(0, bytes.length, bytes)
    ..[bytes.length] = 0;
  return p;
}

String readCString(Pointer<Uint8> p) {
  if (p == nullptr) return '<null>';
  var n = 0;
  while (p[n] != 0) {
    n++;
  }
  return utf8.decode(p.asTypedList(n));
}

// ---- 宿主侧实现：这就是 Flutter 要写的那段 ----
//
// 签名必须逐字对上 `host_call_fn`。`NativeCallable.isolateLocal` 的限制：
// 顶层函数、不捕获、`usize` 用 `IntPtr`、返回 int 要给 exceptionalReturn。
int _hostCall(
  Pointer<Void> ctx,
  Pointer<Uint8> method,
  Pointer<Uint8> params,
  Pointer<Uint8> out,
  int outLen,
) {
  final m = readCString(method);
  final p = params == nullptr ? '' : readCString(params);

  // 宿主按 method 分派。真实实现会检查 manifest.permissions；这里只验**写回**这一层。
  final Map<String, Object?> reply;
  switch (m) {
    case 'kv.get':
      reply = {'ok': true, 'value': 'v-$p'};
    case 'fs.read':
      reply = {'ok': false, 'error': 'permission denied', 'code': 403};
    default:
      reply = {'ok': false, 'error': 'unknown method: $m'};
  }

  final bytes = utf8.encode(jsonEncode(reply));
  if (bytes.length > outLen) {
    // 契约细节：out 不够时必须**不写**并报告需要多少。
    // XiAnHost 那边怎么表示这一点要去核对（这里返回需要的长度，调用方可重试）。
    return bytes.length;
  }
  out.asTypedList(outLen).setRange(0, bytes.length, bytes);
  return bytes.length;
}

int failures = 0;

void check(String what, Object? actual, Object? expected) {
  final ok = actual == expected;
  if (!ok) failures++;
  print('${ok ? "ok  " : "FAIL"}  $what = $actual${ok ? "" : " (期望 $expected)"}');
}

void main() {
  final dll = File.fromUri(Platform.script)
      .parent
      .uri
      .resolve('target/debug/abi_probe.dll')
      .toFilePath();
  if (!File(dll).existsSync()) {
    print('找不到产物：$dll\n先 `cargo build`。');
    exit(2);
  }
  final lib = DynamicLibrary.open(dll);

  final int Function(
    Pointer<Void>, // cb
    Pointer<Void>, // ctx
    Pointer<Uint8>, // method
    Pointer<Uint8>, // params
    Pointer<Uint8>, // out
    int, // out_len（C 侧是 usize，Dart 侧写 int）
  ) sim = lib.lookupFunction<
      IntPtr Function(Pointer<Void>, Pointer<Void>, Pointer<Uint8>, Pointer<Uint8>,
          Pointer<Uint8>, IntPtr),
      int Function(Pointer<Void>, Pointer<Void>, Pointer<Uint8>, Pointer<Uint8>,
          Pointer<Uint8>, int)>('frame_simulate_host_call');

  final cb = NativeCallable<
      IntPtr Function(Pointer<Void>, Pointer<Uint8>, Pointer<Uint8>, Pointer<Uint8>,
          IntPtr)>.isolateLocal(_hostCall, exceptionalReturn: -1);

  final out = _malloc(512);
  final method = toCString('kv.get');
  final params = toCString('theme');

  // ---- 1. Rust 调宿主，宿主往 Rust 的 buffer 里写 ----
  final n = sim(cb.nativeFunction.cast<Void>(), nullptr, method, params, out, 512);
  check('返回的字节数与实际写入一致', n, utf8.encode(readCString(out)).length);

  final written = readCString(out); // 写的是 JSON，不含 0 字节，按 C 串读就够
  final reply = jsonDecode(written) as Map<String, Object?>;
  check('宿主写回的 ok', reply['ok'], true);
  check('宿主读到了 method 之外的 params', reply['value'], 'v-theme');
  print('      写回内容：$written（$n 字节）');

  // ---- 2. 分派：另一个 method 走另一个分支 ----
  final m2 = toCString('fs.read');
  final n2 = sim(cb.nativeFunction.cast<Void>(), nullptr, m2, toCString('x'), out, 512);
  final r2 = jsonDecode(readCString(out)) as Map<String, Object?>;
  check('拒绝路径的 ok', r2['ok'], false);
  check('拒绝路径的 code', r2['code'], 403);
  print('      写回内容：${readCString(out)}（$n2 字节）');

  // ---- 3. buffer 太小：不许写坏，且要报告所需长度 ----
  final small = _malloc(8);
  // malloc 的内存是**未初始化**的：第一版直接断言「第 0 字节是 0」，
  // 拿到 160 —— 那是内存里的旧数据，不是我写坏的。先清零再验。
  small.asTypedList(8).fillRange(0, 8, 0);
  final needed = sim(cb.nativeFunction.cast<Void>(), nullptr, method, params, small, 8);
  check('buffer 不足时报告所需长度', needed > 8, true);
  check('且没有写坏 buffer（8 字节全仍是 0）',
      small.asTypedList(8).every((b) => b == 0), true);

  // ---- 4. 没传回调：不能与「写了 0 字节」混淆 ----
  // `usize::MAX` 过边界后在 Dart 侧是 **-1**：`IntPtr` 映射成有符号 64 位整数。
  // 这不是 bug，是跨语言表示 —— 但它意味着「用 usize::MAX 表示错误」在 Dart 侧
  // 必须按 -1 比较，而 0 是合法的「写了 0 字节」。真接 ABI v3 时要核对
  // XiAnHost 用什么表示错误，别把这个约定自己发明一遍。
  check('无回调返回 usize::MAX（Dart 侧 -1）',
      sim(nullptr, nullptr, method, params, out, 512), -1);

  cb.close();
  _free(out);
  _free(small);
  _free(method);
  _free(params);
  _free(m2);

  print(failures == 0
      ? '\n[全部通过] Dart 能当 ABI v3 宿主：按 method 分派、往 Rust 的 buffer 写、按契约返回长度'
      : '\n[$failures 条失败]');
  exit(failures == 0 ? 0 : 1);
}
