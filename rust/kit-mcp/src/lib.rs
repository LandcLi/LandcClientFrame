//! `kit-mcp` —— MCP（Model Context Protocol）的协议层。
//!
//! # 为什么这一层要进库
//!
//! 「把一批工具暴露成 MCP」不是某一个插件的需求：任何插件集合都要做同一件事
//! —— 认 `initialize` / `tools/list` / `tools/call`，回 JSON-RPC 2.0 的信封。
//! 手写三遍的代价不是三倍代码，是**三份略有差异的协议**：一处漏了 `isError`，
//! 客户端就把失败当成功显示；一处把错误的 id 回成 `null`，客户端就永远等不到结果。
//!
//! # 这一层不做什么
//!
//! - 不认识「端点」「注册表」「插件」：那是调用方的业务，这里只有协议。
//! - 不做 SSE 长连接，只实现 Streamable HTTP 的**无状态 JSON 形态**：
//!   POST 一次、回一个 JSON-RPC 对象、`Connection: close`。这与 `kit-http` 的
//!   能力边界一致 —— 它明确不做 keep-alive，硬要在上面做 SSE 只会得到一堆
//!   「看起来像流、实际每 5 秒断一次」的半成品。
//! - 不校验工具参数：`inputSchema` 是声明给客户端看的，参数合不合法归工具实现方。

use serde_json::{json, Value};

use kit_http::{Request, Response};

/// 本实现声明的协议版本。协商时若客户端要的版本在 [`SUPPORTED_VERSIONS`] 里，
/// 就回它要的那个 —— 客户端按自己那版解析，回一个它不认识的版本等于断线。
pub const PROTOCOL_VERSION: &str = "2025-06-18";

/// 认识但不必逐条实现的版本。这三版在 `initialize` / `tools.list` / `tools.call`
/// 上的形状一致，差异集中在我们没有实现的能力（sampling、resources、prompts）上。
pub const SUPPORTED_VERSIONS: &[&str] = &["2025-06-18", "2025-03-26", "2024-11-05"];

const CONTENT_TYPE: &str = "application/json; charset=utf-8";

/// JSON-RPC 2.0 错误码。用常量而不是散落的字面量：客户端可能按码分支。
pub mod code {
    pub const PARSE_ERROR: i64 = -32700;
    pub const INVALID_REQUEST: i64 = -32600;
    pub const METHOD_NOT_FOUND: i64 = -32601;
    pub const INVALID_PARAMS: i64 = -32602;
    pub const INTERNAL_ERROR: i64 = -32603;
}

/// 一个 JSON-RPC 错误。`message` 尽量写成**人话**：它会被原样显示给
/// 坐在 MCP 客户端里的人，而不是只进日志。
#[derive(Debug, Clone, PartialEq)]
pub struct RpcError {
    pub code: i64,
    pub message: String,
    pub data: Option<Value>,
}

impl RpcError {
    pub fn new(code: i64, message: impl Into<String>) -> Self {
        RpcError {
            code,
            message: message.into(),
            data: None,
        }
    }

    pub fn invalid_params(message: impl Into<String>) -> Self {
        Self::new(code::INVALID_PARAMS, message)
    }

    pub fn method_not_found(method: &str) -> Self {
        Self::new(code::METHOD_NOT_FOUND, format!("未知方法: {method}"))
    }

    pub fn with_data(mut self, data: Value) -> Self {
        self.data = Some(data);
        self
    }
}

/// 解析出来的一次调用。
///
/// `id` 为 `None` 表示**通知**（notifications/*）：按规范不能回响应。
/// 把这件事编码进类型，而不是让每个调用方自己判断 —— 忘了判断的那个分支
/// 会给通知回一个响应，严格的客户端会因此判定协议错。
#[derive(Debug, Clone, PartialEq)]
pub struct RpcRequest {
    pub id: Option<Value>,
    pub method: String,
    pub params: Value,
}

impl RpcRequest {
    pub fn is_notification(&self) -> bool {
        self.id.is_none()
    }

    /// 取一个字符串参数。缺失或类型不对都算调用方的错，带上参数名回报。
    pub fn str_param(&self, key: &str) -> Result<&str, RpcError> {
        self.params
            .get(key)
            .and_then(Value::as_str)
            .ok_or_else(|| RpcError::invalid_params(format!("缺参数 {key}（字符串）")))
    }
}

/// 严格解析一条 JSON-RPC 2.0 请求。
///
/// `jsonrpc` 字段必须**恰好**是 `"2.0"`：放行 `"2"` 或缺失，会让一个拼错的客户端
/// 以为自己连上了，而错误要到某次 `tools/call` 才显形。
pub fn parse_request(body: &str) -> Result<RpcRequest, RpcError> {
    let v: Value = serde_json::from_str(body)
        .map_err(|e| RpcError::new(code::PARSE_ERROR, format!("请求不是 JSON：{e}")))?;
    let obj = v
        .as_object()
        .ok_or_else(|| RpcError::new(code::INVALID_REQUEST, "JSON-RPC 请求必须是对象"))?;

    match obj.get("jsonrpc").and_then(Value::as_str) {
        Some("2.0") => {}
        _ => {
            return Err(RpcError::new(
                code::INVALID_REQUEST,
                "jsonrpc 必须是 \"2.0\"",
            ))
        }
    }

    let method = obj
        .get("method")
        .and_then(Value::as_str)
        .filter(|m| !m.is_empty())
        .ok_or_else(|| RpcError::new(code::INVALID_REQUEST, "缺 method（非空字符串）"))?
        .to_string();

    // 显式 `"id": null` 按通知处理：回 `id: null` 的响应在多数客户端里会被丢弃，
    // 与其产生一条无主的响应，不如当作「不需要回」。
    let id = obj.get("id").filter(|v| !v.is_null()).cloned();
    let params = obj.get("params").cloned().unwrap_or(Value::Null);

    Ok(RpcRequest { id, method, params })
}

pub fn result_response(id: &Value, result: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

pub fn error_response(id: Option<&Value>, err: &RpcError) -> Value {
    let mut e = json!({ "code": err.code, "message": err.message });
    if let Some(d) = &err.data {
        e["data"] = d.clone();
    }
    json!({
        "jsonrpc": "2.0",
        "id": id.cloned().unwrap_or(Value::Null),
        "error": e
    })
}

/// `initialize` 的结果。
///
/// `listChanged: false` 是**承诺**而不是占位：本实现没有 SSE，无法主动推送
/// 「工具表变了」。写成 `true` 会让客户端挂一个永远等不到的监听。
pub fn initialize_result(
    server_name: &str,
    server_version: &str,
    requested: Option<&str>,
) -> Value {
    let version = requested
        .filter(|v| SUPPORTED_VERSIONS.contains(v))
        .unwrap_or(PROTOCOL_VERSION);
    json!({
        "protocolVersion": version,
        "capabilities": { "tools": { "listChanged": false } },
        "serverInfo": { "name": server_name, "version": server_version }
    })
}

pub fn tools_list_result(tools: Vec<Value>) -> Value {
    json!({ "tools": tools })
}

/// `tools/call` 的结果。
///
/// 业务失败走 `isError: true` 而不是 JSON-RPC error：前者客户端会把 `content`
/// 里的文字显示给用户，后者通常只显示一句「调用失败」。工具执行出错属于
/// **业务结果**，不属于协议错误。
pub fn tool_result(text: &str, is_error: bool) -> Value {
    json!({
        "content": [{ "type": "text", "text": text }],
        "isError": is_error
    })
}

/// 把一次 HTTP 请求走完：方法检查 → 解析 → 分派 → 组响应。
///
/// `dispatch` 只处理「方法名 → 结果」，不关心 id、通知、HTTP 状态码 ——
/// 那些是协议层的事，不该在每个 handler 里重写一遍。
pub fn serve_http<F>(req: &Request, dispatch: F) -> Response
where
    F: Fn(&RpcRequest) -> Result<Value, RpcError>,
{
    if req.method != "POST" {
        // 405 而不是 404：路径是对的，方法不对。客户端如果把 404 当成「这个端点
        // 不存在」，配置排查会绕远路。
        let e = RpcError::new(
            code::INVALID_REQUEST,
            "只接受 POST：本服务不提供 SSE 流（GET）与 session 终止（DELETE）",
        );
        return Response::new(405, CONTENT_TYPE, error_response(None, &e).to_string());
    }

    let parsed = match parse_request(&req.body_str()) {
        Ok(r) => r,
        // 解析不了的请求，规范要求 HTTP 400；同时回一个 JSON-RPC 错误体，
        // 方便用 curl 直接看到原因。
        Err(e) => {
            return Response::new(400, CONTENT_TYPE, error_response(None, &e).to_string());
        }
    };

    let is_notification = parsed.is_notification();
    match dispatch(&parsed) {
        Ok(result) => match &parsed.id {
            Some(id) => Response::new(200, CONTENT_TYPE, result_response(id, result).to_string()),
            None => Response::new(202, CONTENT_TYPE, Vec::new()),
        },
        Err(e) => {
            if is_notification {
                // 通知不回错误体：回了也没有 id 可以对应。
                Response::new(202, CONTENT_TYPE, Vec::new())
            } else {
                Response::new(
                    200,
                    CONTENT_TYPE,
                    error_response(parsed.id.as_ref(), &e).to_string(),
                )
            }
        }
    }
}

#[cfg(test)]
mod tests;
