//! `kit-http` —— 够用就好的 HTTP/1.1 传输层。
//!
//! # 为什么这一块必须进库
//!
//! `LandcBookmark` 的 `bookmark-serve` 手写了 351 行 TCP，只解析 `Content-Length`。
//! 而 Dart/Flutter 的 `HttpClient` 在不设 `contentLength` 时会走 **chunked** ——
//! 于是同一个 `POST /api/toggle`：curl 打就 200，App 打就 400 并断连（D063 实测）。
//!
//! 这不是一个应用的 bug：**任何复制这份 serve 的应用都会踩第二次**。所以传输层
//! 进库，chunked 在这里解一次，并且有真 TCP 的断言守着。
//!
//! # 这一层不做什么
//!
//! 不做 keep-alive、不做 TLS、不做 multipart、不做压缩、不做 WebSocket。
//! 它的用途是「给桌面端一个列表页提供数据接口」：一个读接口、几个写接口、一个静态文件。
//! 引一个 web 框架要连带 tokio / axum / tower，依赖面积远大于它做的事。
//!
//! 每条连接 `Connection: close`，处理完就关 —— 这与原实现的语义一致，
//! 页面每 2 秒轮询一次的负载下完全够用。

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::time::Duration;

/// 请求体上限。超过直接 413，不读进内存。
///
/// 存在的理由不是防御攻击者，是防止一个写错单位的 `Content-Length`
/// （比如把字节数写成毫秒数）把进程拖死。
pub const MAX_BODY: usize = 8 * 1024 * 1024;

/// 一次请求。
#[derive(Debug, Clone, Default)]
pub struct Request {
    pub method: String,
    pub path: String,
    pub headers: HashMap<String, String>,
    pub body: Vec<u8>,
    query: HashMap<String, String>,
}

impl Request {
    /// 查询参数。**已百分号解码**，中文关键词能直接用。
    pub fn query(&self, key: &str) -> Option<&str> {
        self.query.get(key).map(|s| s.as_str())
    }

    /// 请求体按 UTF-8 解读（非法字节用替换字符，不 panic）。
    pub fn body_str(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }

    /// 请求体当 JSON 解。错误信息是**给人看的中文**，直接可以回给客户端。
    pub fn json(&self) -> Result<serde_json::Value, String> {
        serde_json::from_slice(&self.body).map_err(|e| format!("请求不是 JSON：{e}"))
    }
}

/// 一次响应。
#[derive(Debug, Clone)]
pub struct Response {
    pub code: u16,
    pub content_type: String,
    pub body: Vec<u8>,
}

impl Response {
    pub fn new(code: u16, content_type: &str, body: impl Into<Vec<u8>>) -> Self {
        Response {
            code,
            content_type: content_type.to_string(),
            body: body.into(),
        }
    }

    pub fn text(code: u16, body: &str) -> Self {
        Self::new(code, "text/plain; charset=utf-8", body.as_bytes().to_vec())
    }

    pub fn html(body: impl Into<Vec<u8>>) -> Self {
        Self::new(200, "text/html; charset=utf-8", body)
    }

    /// `{"ok":true,"data":…}`
    pub fn ok_json(data: serde_json::Value) -> Self {
        let v = serde_json::json!({"ok": true, "data": data});
        Self::new(200, "application/json; charset=utf-8", v.to_string())
    }

    /// `{"ok":false,"error":…}`
    pub fn err_json(code: u16, msg: &str) -> Self {
        let v = serde_json::json!({"ok": false, "error": msg});
        Self::new(code, "application/json; charset=utf-8", v.to_string())
    }

    pub fn write_to(&self, s: &mut impl Write) -> std::io::Result<()> {
        let head = format!(
            "HTTP/1.1 {} {}\r\nContent-Type: {}\r\nContent-Length: {}\r\n\
             Cache-Control: no-store\r\nConnection: close\r\n\r\n",
            self.code,
            reason(self.code),
            self.content_type,
            self.body.len()
        );
        s.write_all(head.as_bytes())?;
        s.write_all(&self.body)?;
        s.flush()
    }
}

pub fn reason(code: u16) -> &'static str {
    match code {
        200 => "OK",
        400 => "Bad Request",
        404 => "Not Found",
        405 => "Method Not Allowed",
        413 => "Payload Too Large",
        _ => "Error",
    }
}

/// 读一次请求。**连接干净关闭时返回 `Ok(None)`**，不是错误。
pub fn read_request<R: BufRead>(reader: &mut R) -> std::io::Result<Option<Request>> {
    let mut first = String::new();
    if reader.read_line(&mut first)? == 0 {
        return Ok(None);
    }
    if first.trim().is_empty() {
        return Ok(None);
    }
    let parts: Vec<&str> = first.split_whitespace().collect();
    if parts.len() < 2 {
        return Err(invalid("请求行不是 `方法 路径 版本`"));
    }
    let method = parts[0].to_string();
    let target = parts[1].to_string();

    let mut headers: HashMap<String, String> = HashMap::new();
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line)? == 0 {
            break;
        }
        if line.trim().is_empty() {
            break;
        }
        if let Some((k, v)) = line.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }

    let body = if is_chunked(&headers) {
        read_chunked(reader)?
    } else {
        let len: usize = headers
            .get("content-length")
            .and_then(|v| v.trim().parse().ok())
            .unwrap_or(0);
        if len > MAX_BODY {
            return Err(invalid("请求体超过上限"));
        }
        let mut buf = vec![0u8; len];
        if len > 0 {
            reader.read_exact(&mut buf)?;
        }
        buf
    };

    let (path, query) = match target.split_once('?') {
        Some((p, q)) => (p.to_string(), parse_query(q)),
        None => (target, HashMap::new()),
    };

    Ok(Some(Request {
        method,
        path,
        headers,
        body,
        query,
    }))
}

fn is_chunked(headers: &HashMap<String, String>) -> bool {
    headers
        .get("transfer-encoding")
        .map(|v| v.to_ascii_lowercase().contains("chunked"))
        .unwrap_or(false)
}

/// `Transfer-Encoding: chunked` 解码。
///
/// 这是 D063 的那个坑本身：Dart 的 `HttpClient` 在没设 `contentLength` 时用它。
/// 格式是 `<十六进制长度>\r\n<内容>\r\n` 重复，以长度 `0` 结束，随后是（通常为空的）trailer。
fn read_chunked<R: BufRead>(reader: &mut R) -> std::io::Result<Vec<u8>> {
    let mut out: Vec<u8> = Vec::new();
    loop {
        let mut size_line = String::new();
        if reader.read_line(&mut size_line)? == 0 {
            return Err(invalid("chunked 请求在长度行处提前结束"));
        }
        let hex = size_line.trim();
        // 允许 `1a;ext=1` 这种 chunk 扩展，只用分号前那一段。
        let hex = hex.split(';').next().unwrap_or("").trim();
        let size = usize::from_str_radix(hex, 16).map_err(|_| invalid("chunk 长度不是十六进制"))?;
        if size == 0 {
            // 吃掉 trailer，直到空行。
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line)? == 0 {
                    break;
                }
                if line.trim().is_empty() {
                    break;
                }
            }
            return Ok(out);
        }
        if out.len() + size > MAX_BODY {
            return Err(invalid("chunked 请求体超过上限"));
        }
        let mut buf = vec![0u8; size];
        reader.read_exact(&mut buf)?;
        out.extend_from_slice(&buf);
        // 每个 chunk 后面必须跟一个 CRLF。
        let mut crlf = [0u8; 2];
        reader.read_exact(&mut crlf)?;
        if &crlf != b"\r\n" {
            return Err(invalid("chunk 后面不是 CRLF"));
        }
    }
}

fn invalid(msg: &str) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidData, msg.to_string())
}

fn parse_query(q: &str) -> HashMap<String, String> {
    q.split('&')
        .filter(|s| !s.is_empty())
        .filter_map(|kv| {
            let (k, v) = kv.split_once('=')?;
            Some((pct(k), pct(v)))
        })
        .collect()
}

/// 最小 percent-decode：`%XX` 与 `+`。中文关键词必须能传上来，
/// 否则「搜中文」在页面里静默变成搜百分号。
///
/// 按**字节**处理而不是按 `&str` 切片：`%` 后面那两个字节未必落在字符边界上，
/// 切片会 panic。非法的 `%` 序列原样保留（不是一个字节少一个字节）。
pub fn pct(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'%' if i + 2 < bytes.len() => match (hexval(bytes[i + 1]), hexval(bytes[i + 2])) {
                (Some(hi), Some(lo)) => {
                    out.push(hi << 4 | lo);
                    i += 3;
                }
                _ => {
                    out.push(bytes[i]);
                    i += 1;
                }
            },
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hexval(c: u8) -> Option<u8> {
    match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        b'A'..=b'F' => Some(c - b'A' + 10),
        _ => None,
    }
}

/// 监听循环。**只绑回环**：这一端给本机的页面与 `adb reverse` 用，不该暴露到局域网。
///
/// 返回实际端口（`port=0` 时由系统分配，测试用得上）。
pub fn serve<F>(port: u16, handler: F) -> std::io::Result<u16>
where
    F: Fn(&Request) -> Response + Send + Sync + 'static,
{
    let listener = TcpListener::bind(("127.0.0.1", port))?;
    let actual = listener.local_addr()?.port();
    let handler = Arc::new(handler);
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            match stream {
                Ok(s) => {
                    let h = Arc::clone(&handler);
                    std::thread::spawn(move || {
                        let _ = handle(&*h, s);
                    });
                }
                Err(e) => eprintln!("accept 失败：{e}"),
            }
        }
    });
    Ok(actual)
}

fn handle<F>(handler: &F, mut s: TcpStream) -> std::io::Result<()>
where
    F: Fn(&Request) -> Response,
{
    s.set_read_timeout(Some(Duration::from_secs(5)))?;
    let mut reader = BufReader::new(s.try_clone()?);
    let req = match read_request(&mut reader) {
        Ok(Some(r)) => r,
        Ok(None) => return Ok(()),
        Err(e) => {
            let res = Response::err_json(400, &format!("请求读不动：{e}"));
            return res.write_to(&mut s);
        }
    };
    let res = handler(&req);
    res.write_to(&mut s)
}

#[cfg(test)]
mod tests;
