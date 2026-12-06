"""把 abi_probe.dll 当外部程序来用：只认 C ABI，不认 Rust。"""
import ctypes, os, pathlib, tempfile

DLL = str(pathlib.Path(__file__).parent / "target" / "debug" / "abi_probe.dll")
lib = ctypes.CDLL(DLL)
lib.frame_store_count.restype = ctypes.c_int
lib.frame_store_push.restype = ctypes.c_int
lib.frame_store_push.argtypes = [ctypes.c_char_p, ctypes.c_char_p]
lib.frame_store_count.argtypes = [ctypes.c_char_p]
lib.frame_lock_acquire.restype = ctypes.c_void_p
lib.frame_lock_acquire.argtypes = [ctypes.c_char_p]
lib.frame_lock_release.argtypes = [ctypes.c_void_p]
lib.frame_bounds_scope.restype = ctypes.c_int
lib.frame_bounds_scope.argtypes = [ctypes.c_void_p, ctypes.c_char_p,
                                   ctypes.POINTER(ctypes.c_ubyte), ctypes.POINTER(ctypes.c_uint32)]
lib.frame_bounds_manual_one.restype = ctypes.c_void_p
lib.frame_bounds_manual_one.argtypes = [ctypes.c_char_p, ctypes.c_ubyte, ctypes.c_uint32]
lib.frame_bounds_free.argtypes = [ctypes.c_void_p]
lib.frame_str_free.argtypes = [ctypes.c_void_p]

tmp = tempfile.mkdtemp()
store = os.path.join(tmp, "probe.json").encode()

# 1) 泛型具体化：save<T> / load_or_bootstrap<T> 经薄壳能真落盘
print("count(empty) =", lib.frame_store_count(store))
for s in (b"a", b"b", b"c"):
    rc = lib.frame_store_push(store, s)
    assert rc == 0, f"push rc={rc}"
print("count(3)     =", lib.frame_store_count(store))
assert lib.frame_store_count(store) == 3
size = os.path.getsize(store)
print("file bytes   =", size, "(真落盘)")

# 2) WriteLock：RAII Drop → 显式 release
lock = lib.frame_lock_acquire(store)
assert lock, "acquire 失败"
print("lock ptr     =", hex(lock))
lib.frame_lock_release(lock)
again = lib.frame_lock_acquire(store)
assert again, "release 之后拿不到锁 —— Drop 没被显式化"
lib.frame_lock_release(again)
print("lock release = ok（释放后可重入）")

# 3) ReadBounds：手写一条范围，再按名字查回来
b = lib.frame_bounds_manual_one(b"bookmark", 2, 30)  # 2 = Since, 30 天
assert b
scope = ctypes.c_ubyte(255)
days = ctypes.c_uint32(0)
rc = lib.frame_bounds_scope(b, b"bookmark", ctypes.byref(scope), ctypes.byref(days))
assert rc == 0
print(f"scope(bookmark) = {scope.value} (2=Since), days={days.value}")
assert scope.value == 2 and days.value == 30

# 关键：表里没有的资源必须是 Denied(0)，不是 All(1)
rc = lib.frame_bounds_scope(b, b"note", ctypes.byref(scope), ctypes.byref(days))
assert rc == 0
print(f"scope(note)     = {scope.value} (0=Denied) —— 表外资源不放大")
assert scope.value == 0

print("\n[全部通过] 三条能力经 C ABI 真跑起来了，不是只编过")

# 4) 错误码：补 DenyReason::code() 之后，薄壳只转发，数字过得了 ABI
lib.frame_probe_expired_code.restype = ctypes.c_uint32
lib.frame_probe_unavailable_is_retryable.restype = ctypes.c_int
code = lib.frame_probe_expired_code()
print("expired code  =", code, "(202 期望)")
assert code == 202, f"码没通过 ABI 或定义变了：{code}"
retry = lib.frame_probe_unavailable_is_retryable()
print("unavailable   =", "retryable" if retry == 1 else "NOT retryable")
assert retry == 1, "Unavailable 必须可重试"
print("\n[错误码] 数字由 kit 定义（2xx 段），薄壳一行转发，无第二份映射")

# 5) 反面样本不许与正式码漂移
#
# `frame_denied_kind_borrowed_from_shell` 是「没有 code() 时薄壳只能自己 match」的物证，
# 手写了 6 个数字。它只会在「kit 加变体」时编译失败；如果有人只改数字（比如 Expired
# 202 -> 299），它会静默地停在 2。这条把那种漂移变成红的。
lib.frame_probe_borrowed_matches_code.restype = ctypes.c_int
same = lib.frame_probe_borrowed_matches_code()
print("borrowed==code =", same, "(1 期望)")
assert same == 1, "反面样本里的数字与 DenyReason::code() 已经分叉"
print("\n[反面样本] 手写的 6 个数字仍与 kit 的码一致（漂移会红）")
