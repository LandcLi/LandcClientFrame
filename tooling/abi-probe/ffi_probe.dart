// Dart 侧的 abi-probe：回答「移动端宿主用 Flutter」这条拍板的技术前提。
//
// 甲方 2026-12-06 拍定：移动端用 Flutter、两端 UI 分开、核心用 Rust。
// 那么移动端宿主要做的两件事必须成立：
//   (a) 加载 cdylib（`dart:ffi` 的 `DynamicLibrary.open`），并调 C ABI；
//   (b) 把 Dart 函数当回调交给 Rust —— 这是 ABI v3「插件反向调宿主」的方向。
//
// 这个脚本只证明这两件。**它不等于「Android 上能跑」**：这里跑在 Windows 的 Dart VM 上，
// 用的是同一套 `dart:ffi` API，但 Android 还要过 dlopen 路径限制与 ABI 版本对齐，
// 那一步需要真机（`02-roadmap` 阶跃 4 出口最后一条）。
//
// 跑法：dart run ffi_probe.dart

import 'dart:convert';
import 'dart:ffi';
import 'dart:io';

// ---- 不引 package:ffi：只用 dart:ffi + ucrtbase 的 malloc/free ----
// 引 pub 依赖会让这个探针需要联网 pub get，而它该能离线重复跑。
final DynamicLibrary _ucrt = DynamicLibrary.open('ucrtbase.dll');
final Pointer<Uint8> Function(int) _malloc =
    _ucrt.lookupFunction<Pointer<Uint8> Function(IntPtr), Pointer<Uint8> Function(int)>('malloc');
final void Function(Pointer<Uint8>) _free =
    _ucrt.lookupFunction<Void Function(Pointer<Uint8>), void Function(Pointer<Uint8>)>('free');

/// UTF-8 编码 + 结尾 0。返回的指针要 `_free`（或交给 Rust 那份 `frame_str_free`）。
Pointer<Uint8> toCString(String s) {
  final bytes = utf8.encode(s);
  final p = _malloc(bytes.length + 1);
  final view = p.asTypedList(bytes.length + 1);
  view.setRange(0, bytes.length, bytes);
  view[bytes.length] = 0;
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

// ---- 被 Rust 回调的 Dart 函数 ----
// `NativeCallable.isolateLocal` 要求顶层或静态函数、不捕获上下文、参数是 FFI 可表示类型、
// 且返回 `int` 时必须给 `exceptionalReturn` 哨兵（Dart 3.14 的硬约束 —— 函数体抛异常
// 时就返回那个值）。这三条限制本身就是「移动端宿主实现 host_call 时」要遵守的约束。
int _timesThree(int x) => x * 3;

/// 返回**字节数**，不是 `String.length`。
///
/// 这里踩过一次：`utf8.decode(...).length` 数的是 UTF-16 code unit，
/// 「boom」和「磁盘坏了」都得 4 —— 断言两边都过，却完全没验证编码有没有被破坏。
/// 字节数（4 vs 12）才分得开这两件事。
int _byteLen(Pointer<Uint8> msg) => readCStringBytes(msg).length;

/// 内容比对：证明 UTF-8 往返**无损**，而不只是长度像。
const String _expectedCn = '磁盘坏了';
int _isExpectedCn(Pointer<Uint8> msg) => readCString(msg) == _expectedCn ? 1 : 0;

List<int> readCStringBytes(Pointer<Uint8> p) {
  var n = 0;
  while (p[n] != 0) {
    n++;
  }
  return p.asTypedList(n);
}

int failures = 0;

void check(String what, Object actual, Object expected) {
  final ok = actual == expected;
  if (!ok) failures++;
  print('${ok ? "ok  " : "FAIL"}  $what = $actual${ok ? "" : " (期望 $expected)"}');
}

void main() {
  final dll = File.fromUri(Platform.script).parent.uri.resolve('target/debug/abi_probe.dll').toFilePath();
  if (!File(dll).existsSync()) {
    print('找不到产物：$dll\n先 `cargo build` 再跑。');
    exit(2);
  }
  print('加载 ${File(dll).lengthSync()} 字节的 cdylib（Dart 侧不知道它是 Rust）');

  // (a) 加载 + 调能力
  final DynamicLibrary lib;
  try {
    lib = DynamicLibrary.open(dll);
  } catch (e) {
    print('FAIL  DynamicLibrary.open 失败：$e');
    exit(1);
  }
  print('ok    DynamicLibrary.open');

  final int Function(Pointer<Uint8>) storeCount = lib.lookupFunction<
      Int32 Function(Pointer<Uint8>), int Function(Pointer<Uint8>)>('frame_store_count');
  final int Function(Pointer<Uint8>, Pointer<Uint8>) storePush = lib.lookupFunction<
      Int32 Function(Pointer<Uint8>, Pointer<Uint8>),
      int Function(Pointer<Uint8>, Pointer<Uint8>)>('frame_store_push');
  final Pointer<Void> Function(Pointer<Uint8>) lockAcquire = lib.lookupFunction<
      Pointer<Void> Function(Pointer<Uint8>),
      Pointer<Void> Function(Pointer<Uint8>)>('frame_lock_acquire');
  final void Function(Pointer<Void>) lockRelease = lib.lookupFunction<
      Void Function(Pointer<Void>), void Function(Pointer<Void>)>('frame_lock_release');
  final int Function() probeCode = lib.lookupFunction<
      Uint32 Function(), int Function()>('frame_probe_expired_code');

  final dir = Directory.systemTemp.createTempSync('dart-ffi-');
  final storePath = toCString('${dir.path}/probe.json');

  check('count(empty)', storeCount(storePath), 0);
  for (final k in ['a', 'b', 'c']) {
    final s = toCString(k);
    check('push($k)', storePush(storePath, s), 0);
    _free(s);
  }
  check('count(3)', storeCount(storePath), 3);
  final bytes = File('${dir.path}/probe.json').lengthSync();
  print('${bytes > 0 ? "ok  " : "FAIL"}  真落盘 $bytes 字节');
  if (bytes == 0) failures++;

  // RAII 的 Drop 必须能被显式化，否则 Dart 侧没法管锁的生命周期
  final l1 = lockAcquire(storePath);
  check('acquire 拿到锁', l1 != nullptr, true);
  lockRelease(l1);
  final l2 = lockAcquire(storePath);
  check('release 后可重入', l2 != nullptr, true);
  lockRelease(l2);

  // 错误码过 ABI：Dart 侧按数字分支，不解析字符串
  check('expired code', probeCode(), 202);

  // (b) 反向调用：Rust 调 Dart 传进去的函数
  final int Function(Pointer<Void>, int) callBack = lib.lookupFunction<
      Int32 Function(Pointer<Void>, Int32),
      int Function(Pointer<Void>, int)>('frame_call_back');

  final cb = NativeCallable<Int32 Function(Int32)>.isolateLocal(_timesThree, exceptionalReturn: -1);
  check('Rust 调到 Dart 回调', callBack(cb.nativeFunction.cast<Void>(), 7), 21);
  cb.close();

  // 回调带字符串：宿主侧「码 + message」上报的最小形态
  final int Function(Pointer<Void>, Pointer<Uint8>) cbStr = lib.lookupFunction<
      Int32 Function(Pointer<Void>, Pointer<Uint8>),
      int Function(Pointer<Void>, Pointer<Uint8>)>('frame_call_back_with_str');

  final cb2 = NativeCallable<Int32 Function(Pointer<Uint8>)>.isolateLocal(_byteLen,
      exceptionalReturn: -1);
  final msg = toCString('boom'); // 4 字节
  check('Rust 传 ASCII 进 Dart 回调（字节）', cbStr(cb2.nativeFunction.cast<Void>(), msg), 4);
  final msgCn = toCString('磁盘坏了'); // 4 个汉字 → 12 字节
  check('UTF-8 过边界（字节）', cbStr(cb2.nativeFunction.cast<Void>(), msgCn), 12);
  cb2.close();
  _free(msg);
  _free(msgCn);

  // 内容比对：长度对不代表内容对
  final cb3 = NativeCallable<Int32 Function(Pointer<Uint8>)>.isolateLocal(_isExpectedCn,
      exceptionalReturn: -1);
  final msgMatch = toCString('磁盘坏了');
  check('UTF-8 往返无损（内容比对）',
      cbStr(cb3.nativeFunction.cast<Void>(), msgMatch), 1);
  cb3.close();
  _free(msgMatch);

  _free(storePath);
  dir.deleteSync(recursive: true);

  print(failures == 0
      ? '\n[全部通过] Dart 能加载 cdylib、能调 C ABI、能被 Rust 回调 —— Windows 上'
      : '\n[$failures 条失败]');
  exit(failures == 0 ? 0 : 1);
}
