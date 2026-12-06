"""kit-http 的 chunked 解析能力，经 C ABI 真跑一次。"""
import ctypes, pathlib

DLL = str(pathlib.Path(__file__).parent / "target" / "debug" / "abi_probe.dll")
lib = ctypes.CDLL(DLL)

lib.frame_parse_request.restype = ctypes.c_void_p
lib.frame_parse_request.argtypes = [ctypes.c_char_p, ctypes.c_size_t]
lib.frame_request_path.restype = ctypes.c_void_p
lib.frame_request_path.argtypes = [ctypes.c_void_p]
lib.frame_request_query.restype = ctypes.c_void_p
lib.frame_request_query.argtypes = [ctypes.c_void_p, ctypes.c_char_p]
lib.frame_request_body.restype = ctypes.c_void_p
lib.frame_request_body.argtypes = [ctypes.c_void_p]
lib.frame_request_free.argtypes = [ctypes.c_void_p]
lib.frame_str_free.argtypes = [ctypes.c_void_p]


def take(ptr):
    if not ptr:
        return None
    s = ctypes.string_at(ptr).decode()
    lib.frame_str_free(ptr)
    return s


def parse(raw):
    buf = raw
    return lib.frame_parse_request(buf, len(buf))


# 1) 真 chunked：body 用分块编码，没有 Content-Length
chunked = (b"POST /api/add?q=%E4%B8%AD%E6%96%87 HTTP/1.1\r\n"
           b"Host: x\r\nTransfer-Encoding: chunked\r\n\r\n"
           b"7\r\n{\"a\":1}\r\n0\r\n\r\n")
req = parse(chunked)
assert req, "chunked 报文没解析出来"
print("path  =", take(lib.frame_request_path(req)))
print("query =", take(lib.frame_request_query(req, b"q")))
print("body  =", take(lib.frame_request_body(req)))
assert take(lib.frame_request_body(req)) == '{"a":1}', "chunked body 不对"
assert take(lib.frame_request_query(req, b"q")) == "中文", "百分号解码不对"
lib.frame_request_free(req)

# 2) 回归：带 Content-Length 的普通报文仍能解析
plain = (b"POST /api/add HTTP/1.1\r\nHost: x\r\nContent-Length: 7\r\n\r\n{\"a\":1}")
req = parse(plain)
assert req and take(lib.frame_request_body(req)) == '{"a":1}'
print("plain = ok（Content-Length 路径未回归）")
lib.frame_request_free(req)

# 3) 反向：两种长度声明都没有 —— 这正是当初 M2/M3 的坑
nolen = b"POST /api/add HTTP/1.1\r\nHost: x\r\n\r\n{\"a\":1}"
req = parse(nolen)
body = take(lib.frame_request_body(req)) if req else None
print("no-len body =", repr(body), "(空 = 与真机报告一致，读 0 字节)")
assert not body, "如果这里拿得到 body，说明手写解析已经能猜长度了，那 M2/M3 的根因判断要重写"

print("\n[全部通过] chunked 解析经 C ABI 可用；no-len 仍读 0 字节（根因未变）")
