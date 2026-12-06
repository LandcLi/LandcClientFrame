//! `kit-http` 自己的断言。
//!
//! 第一条（`chunked`）是 D063 那场事故的直接护栏：**真 TCP、真 chunked**，
//! 不构造 `Request` 结构体绕过解析。理由是那条缺陷的形态就是「curl 打得通、
//! Dart 打不通」—— 只测「我给一个带 body 的结构体，handler 收到了」永远测不出来。

use std::io::{BufReader, Cursor, Read, Write};
use std::net::TcpStream;

use crate::{read_request, serve, Request, Response};

fn req(raw: &[u8]) -> Option<Request> {
    read_request(&mut BufReader::new(Cursor::new(raw.to_vec()))).unwrap()
}

fn get(raw: &str) -> Request {
    req(raw.as_bytes()).expect("请求行不空")
}

#[test]
fn content_length_的请求体() {
    // 长度用算的，不写死：第一版手写 `17` 而实际是 19 字节，测的正是「长度对不上会怎样」，
    // 结果红在测试本身而不是被测代码。
    let body = "{\"url\":\"a.example\"}";
    let raw = format!("POST /api/add HTTP/1.1\r\nContent-Length: {}\r\n\r\n{}", body.len(), body);
    let r = get(&raw);
    assert_eq!(r.method, "POST");
    assert_eq!(r.body_str(), body);
    assert_eq!(r.json().unwrap()["url"], "a.example");
}

#[test]
fn chunked_的请求体要能解开() {
    // Dart 的 HttpClient 不设 contentLength 时逐字长这样。
    let raw = b"POST /api/toggle HTTP/1.1\r\n\
                Transfer-Encoding: chunked\r\n\r\n\
                7\r\n{\"id\":\"\r\n\
                5\r\nbkm_1\r\n\
                2\r\n\"}\r\n\
                0\r\n\r\n";
    let r = req(raw).expect("chunked 请求应当解析成功");
    assert_eq!(r.body_str(), "{\"id\":\"bkm_1\"}", "chunked 解出来的 body 必须与分段无关");
    assert_eq!(r.json().unwrap()["id"], "bkm_1");
}

#[test]
fn chunked_带扩展与尾部空行() {
    let raw = b"POST /x HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n3;foo=1\r\nabc\r\n0\r\n\r\n";
    let r = req(raw).unwrap();
    assert_eq!(r.body_str(), "abc");
}

#[test]
fn chunked_长度不是十六进制要报错_不是静默空体() {
    // 静默给一个空 body，症状会变成「字段缺失」而不是「传输层坏了」——
    // 排查方向会被引到业务校验上去。
    let raw = b"POST /x HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\nzz\r\nabc\r\n0\r\n\r\n";
    let e = read_request(&mut BufReader::new(Cursor::new(raw.to_vec()))).unwrap_err();
    assert!(e.to_string().contains("十六进制"), "错误要说清是传输层的问题：{e}");
}

#[test]
fn 中文查询参数要解码() {
    let r = get("GET /api/list?q=%E4%B9%A6%E7%AD%BE&tag=rust HTTP/1.1\r\n\r\n");
    assert_eq!(r.path, "/api/list");
    assert_eq!(r.query("q"), Some("书签"));
    assert_eq!(r.query("tag"), Some("rust"));
    assert_eq!(r.query("没有"), None);
}

#[test]
fn 加号当空格_非法百分号原样留() {
    let r = get("GET /api/list?q=a+b%ZZc HTTP/1.1\r\n\r\n");
    assert_eq!(r.query("q"), Some("a b%ZZc"));
}

#[test]
fn 没有长度也没有_chunked_就是空体() {
    let r = get("POST /api/add HTTP/1.1\r\n\r\n");
    assert!(r.body.is_empty());
    assert!(r.json().is_err());
}

#[test]
fn 连接干净关闭返回_none_不是错误() {
    assert!(req(b"").is_none(), "空连接是正常关闭，不该报错");
}

#[test]
fn 响应头里的_content_length_与实际字节数一致() {
    let res = Response::err_json(400, "请求不是 JSON：EOF");
    let mut out: Vec<u8> = Vec::new();
    res.write_to(&mut out).unwrap();
    let text = String::from_utf8_lossy(&out).to_string();
    let declared: usize = text
        .lines()
        .find_map(|l| l.strip_prefix("Content-Length: "))
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    let body_start = text.find("\r\n\r\n").unwrap() + 4;
    assert_eq!(
        declared,
        out.len() - body_start,
        "声明的长度与实际写出的字节数不符（多字节字符最容易在这里错）"
    );
}

/// 端到端：真起一个监听、真发 chunked 请求、真读回响应。
///
/// 这是 D063 的复现条件本身 —— 那一轮就是「服务端手写 TCP 只认 Content-Length，
/// 客户端走 chunked」。在这里通过即证明传输层这一类缺陷被拦住。
#[test]
fn 真_tcp_上_发_chunked_post_要能拿到_200() {
    let port = serve(0, |r: &Request| {
        if r.path == "/api/toggle" && r.method == "POST" {
            match r.json() {
                Ok(v) => Response::ok_json(serde_json::json!({ "id": v["id"] })),
                Err(e) => Response::err_json(400, &e),
            }
        } else {
            Response::text(404, "not found")
        }
    })
    .unwrap();

    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    let raw = "POST /api/toggle HTTP/1.1\r\nHost: 127.0.0.1\r\n\
               Transfer-Encoding: chunked\r\n\r\n\
               7\r\n{\"id\":\"\r\n5\r\nbkm_1\r\n2\r\n\"}\r\n0\r\n\r\n";
    s.write_all(raw.as_bytes()).unwrap();

    let mut buf = Vec::new();
    s.read_to_end(&mut buf).unwrap();
    let resp = String::from_utf8_lossy(&buf).to_string();
    assert!(resp.starts_with("HTTP/1.1 200"), "chunked 请求被打回了：{resp}");
    assert!(resp.contains("bkm_1"), "响应里该有请求体里的 id：{resp}");
}
