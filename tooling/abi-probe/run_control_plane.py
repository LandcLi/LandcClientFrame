"""控制平面端到端：造一张真票 -> 经 C ABI 验回来 -> 判覆盖 -> 试四种拒绝。

为什么单独一个脚本：`run_probe.py` 验的是**数据平面**（store / lock / bounds），
`run_http_probe.py` 验**传输层**（chunked）。控制平面（验签 / 撤销 / 归属 / 覆盖）
此前只有符号、没有调用 —— 手上没票。这里补上。

判据：
  1. 未撤销 + 票覆盖 read -> 拿到 ctx，subject 正确，allows(read)=0
  2. 票没覆盖的动作与资源 -> allows 返回 1（不是「静默放行」）
  3. 撤销 -> null（fail-closed）
  4. 撤销表不可达 -> null（根因：`Unavailable` 必须 fail-closed）
  5. 篡改一个字符 -> null（签名真的在起作用，不是摆设）
  6. 过期 -> null 且码是 202（**能分出原因**，这是 D069 补码的目的）
  7. 不覆盖 -> 码 205；三种 401 场景码各不相同 —— 否则 C 侧只能匹配字符串
"""

import ctypes
import pathlib
import time

DLL = str(pathlib.Path(__file__).parent / "target" / "debug" / "abi_probe.dll")
lib = ctypes.CDLL(DLL)

REV_FN = ctypes.CFUNCTYPE(ctypes.c_int, ctypes.c_char_p)

lib.frame_probe_mint_ticket.restype = ctypes.c_int
lib.frame_probe_mint_ticket.argtypes = [
    ctypes.c_char_p, ctypes.c_char_p, ctypes.c_char_p,
    ctypes.POINTER(ctypes.c_char_p), ctypes.POINTER(ctypes.c_char_p),
]
lib.frame_auth_from_ticket.restype = ctypes.c_void_p
lib.frame_auth_from_ticket.argtypes = [
    ctypes.c_char_p, ctypes.c_char_p, ctypes.c_int64, REV_FN,
]
lib.frame_auth_from_ticket_coded.restype = ctypes.c_void_p
lib.frame_auth_from_ticket_coded.argtypes = [
    ctypes.c_char_p, ctypes.c_char_p, ctypes.c_int64, REV_FN,
    ctypes.POINTER(ctypes.c_uint32), ctypes.POINTER(ctypes.c_char_p),
]
lib.frame_auth_subject_id.restype = ctypes.c_char_p
lib.frame_auth_subject_id.argtypes = [ctypes.c_void_p]
lib.frame_auth_allows.restype = ctypes.c_int
lib.frame_auth_allows.argtypes = [ctypes.c_void_p, ctypes.c_char_p, ctypes.c_char_p]
lib.frame_auth_free.argtypes = [ctypes.c_void_p]
lib.frame_str_free.argtypes = [ctypes.c_void_p]

failures = 0


def check(what, actual, expected):
    global failures
    ok = actual == expected
    if not ok:
        failures += 1
    print(f"{'ok  ' if ok else 'FAIL'}  {what} = {actual}" + ("" if ok else f" (期望 {expected})"))


def mint(subject=b"u-1", resource=b"bookmark", action=b"read"):
    pk, tk = ctypes.c_char_p(), ctypes.c_char_p()
    rc = lib.frame_probe_mint_ticket(subject, resource, action,
                                     ctypes.byref(pk), ctypes.byref(tk))
    assert rc == 0, f"mint rc={rc}"
    return pk.value, tk.value


def verify_coded(ticket, pk, now, revoked):
    code = ctypes.c_uint32(0xDEAD)
    msg = ctypes.c_char_p(b"")
    ctx = lib.frame_auth_from_ticket_coded(
        ticket, pk, now, REV_FN(lambda nonce: revoked),
        ctypes.byref(code), ctypes.byref(msg))
    text = msg.value.decode() if msg.value else ""
    if msg.value:
        lib.frame_str_free(msg)
    return ctx, code.value, text


pk, ticket = mint()
now = int(time.time())

check("公钥长度（64 hex）", len(pk), 64)
check("票是两段 base64url", ticket.count(b"."), 1)

# ---- 1. 正常：未撤销、覆盖 read ----
not_revoked = REV_FN(lambda nonce: 0)
ctx = lib.frame_auth_from_ticket(ticket, pk, now, not_revoked)
check("验签通过拿到 ctx", ctx is not None and ctx != 0, True)
check("subject_id", lib.frame_auth_subject_id(ctx), b"u-1")
check("allows(bookmark, read)", lib.frame_auth_allows(ctx, b"bookmark", b"read"), 0)
check("allows(bookmark, delete) 票没给", lib.frame_auth_allows(ctx, b"bookmark", b"delete"), 1)
check("allows(folder, read) 票没覆盖", lib.frame_auth_allows(ctx, b"folder", b"read"), 1)
lib.frame_auth_free(ctx)

# ---- 2. 撤销 -> fail-closed ----
revoked = REV_FN(lambda nonce: 1)
ctx, code, text = verify_coded(ticket, pk, now, 1)
check("已撤销 -> 没有 ctx", ctx is None or ctx == 0, True)
check("已撤销的码（203）", code, 203)
print(f"      原因：{text}")

# ---- 3. 撤销表不可达 -> fail-closed ----
ctx, code, text = verify_coded(ticket, pk, now, 2)
check("撤销表不可达 -> 没有 ctx", ctx is None or ctx == 0, True)
check("不可达的码（206，可重试）", code, 206)
print(f"      原因：{text}")

# ---- 4. 篡改：把票里的主体改成别人（攻击者最想做的那个动作）----
# 第一版这里是「改最后一个字符」，结果变异 M4（跳过验签）**照样绿** ——
# 因为 base64 末字符的填充位被解码器判成非规范编码，压根没解出一份不同的 payload，
# 测的是解码器的严格性，不是签名。改成重新编码一份合法 payload、但签名不动。
import base64
import json

payload_b64, sig_b64 = ticket.split(b".")
payload_raw = base64.urlsafe_b64decode(payload_b64 + b"=" * (-len(payload_b64) % 4))
obj = json.loads(payload_raw)
obj["subject"]["id"] = "u-999"
forged = (base64.urlsafe_b64encode(json.dumps(obj, separators=(",", ":")).encode()).rstrip(b"=")
          + b"." + sig_b64)
ctx, code, text = verify_coded(forged, pk, now, 0)
check("改主体（合法 base64，签名不动）-> 没有 ctx", ctx is None or ctx == 0, True)
check("改主体的码（201）", code, 201)
print(f"      原因：{text}")

# 顺带两条确定性的单点断言，分别打两个不同的机制：
#
# 1) 改签名段**第一个字符**（6 个有效位全变）-> 必须拒。这测签名。
# 2) 塞一个非 base64url 字符（`!`）-> 必须拒。这测解码器。
#
# 为什么不用「改最后一个字符」：base64 末字符只有部分位是有效位，改它**可能**只动了
# 填充位、解出的字节与原来相同 —— 那这条断言的结果就取决于那一瞬间票串长什么样，
# 是**不确定的测试**。第一版就是这么写的，跑 M4（跳过验签）时它会随机地绿或红。
sig_tampered = (
    payload_b64 + b"."
    + (b"B" if sig_b64[0:1] != b"B" else b"C") + sig_b64[1:]
)
ctx, code, _ = verify_coded(sig_tampered, pk, now, 0)
check("改签名首字符（有效位）-> 没有 ctx", ctx is None or ctx == 0, True)

invalid_char = payload_b64 + b".!" + sig_b64[1:]
ctx, code, _ = verify_coded(invalid_char, pk, now, 0)
check("非 base64url 字符 -> 没有 ctx", ctx is None or ctx == 0, True)

# ---- 5. 过期：now 推到 2 小时后（票 1 小时有效）----
ctx, code, text = verify_coded(ticket, pk, now + 7200, 0)
check("过期 -> 没有 ctx", ctx is None or ctx == 0, True)
check("过期的码（202，该重签）", code, 202)
print(f"      原因：{text}")

# ---- 6. 不覆盖：票只给 read，却拿 delete 去验也不会因「不覆盖」而拒票
#        （覆盖判断发生在 allows，不在验签）—— 所以换成「用另一张票验另一个资源」
pk2, ticket2 = mint(subject=b"u-2", resource=b"folder", action=b"read")
ctx, code, _ = verify_coded(ticket2, pk2, now, 0)
check("另一张票能验过", code, 0)
check("但读不到 bookmark", lib.frame_auth_allows(ctx, b"bookmark", b"read"), 1)
lib.frame_auth_free(ctx)

# ---- 7. 三种拒绝的码互不相同（C 侧才能分支）----
codes = set()
for bad_now, rev in ((now + 7200, 0), (now, 1), (now, 2)):
    _, c, _ = verify_coded(ticket, pk, bad_now, rev)
    codes.add(c)
_, forged_code, _ = verify_coded(forged, pk, now, 0)
codes.add(forged_code)
check("四种拒绝给出四个不同的码", len(codes), 4)
print(f"      码集合：{sorted(codes)}")

print()
if failures == 0:
    print("[全部通过] 控制平面经 C ABI 端到端可用：造票 / 验签 / 撤销 / 归属 / 覆盖 / 拒因")
else:
    print(f"[{failures} 条失败]")

raise SystemExit(0 if failures == 0 else 1)
