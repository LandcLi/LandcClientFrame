use super::*;

fn post(body: &str) -> Request {
    let mut r = Request::default();
    r.method = "POST".to_string();
    r.path = "/mcp/demo".to_string();
    r.body = body.as_bytes().to_vec();
    r
}

fn body_of(res: &Response) -> Value {
    serde_json::from_slice(&res.body).unwrap_or(Value::Null)
}

// ---------- 解析 ----------

#[test]
fn parses_a_normal_request() {
    let r = parse_request(r#"{"jsonrpc":"2.0","id":7,"method":"tools/list"}"#).unwrap();
    assert_eq!(r.id, Some(json!(7)));
    assert_eq!(r.method, "tools/list");
    assert!(!r.is_notification());
}

#[test]
fn missing_id_is_a_notification() {
    let r = parse_request(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#).unwrap();
    assert!(r.is_notification());
}

#[test]
fn explicit_null_id_is_treated_as_notification() {
    // 回一条 id:null 的响应在多数客户端里会被丢弃，等于白发一条。
    let r = parse_request(r#"{"jsonrpc":"2.0","id":null,"method":"ping"}"#).unwrap();
    assert!(r.is_notification());
}

#[test]
fn rejects_wrong_jsonrpc_version() {
    let e = parse_request(r#"{"jsonrpc":"2","id":1,"method":"ping"}"#).unwrap_err();
    assert_eq!(e.code, code::INVALID_REQUEST);
}

#[test]
fn rejects_non_json() {
    let e = parse_request("not json").unwrap_err();
    assert_eq!(e.code, code::PARSE_ERROR);
}

#[test]
fn rejects_missing_method() {
    let e = parse_request(r#"{"jsonrpc":"2.0","id":1}"#).unwrap_err();
    assert_eq!(e.code, code::INVALID_REQUEST);
}

#[test]
fn rejects_empty_method() {
    let e = parse_request(r#"{"jsonrpc":"2.0","id":1,"method":""}"#).unwrap_err();
    assert_eq!(e.code, code::INVALID_REQUEST);
}

#[test]
fn rejects_non_object() {
    let e = parse_request("[1,2,3]").unwrap_err();
    assert_eq!(e.code, code::INVALID_REQUEST);
}

// ---------- 版本协商 ----------

#[test]
fn echoes_a_supported_version() {
    let v = initialize_result("s", "1.0", Some("2025-03-26"));
    assert_eq!(v["protocolVersion"], "2025-03-26");
}

#[test]
fn falls_back_to_latest_for_unknown_version() {
    let v = initialize_result("s", "1.0", Some("1999-01-01"));
    assert_eq!(v["protocolVersion"], PROTOCOL_VERSION);
}

#[test]
fn initialize_never_claims_list_changed() {
    // 没有 SSE 就不能承诺推送；写成 true 会让客户端挂一个永远等不到的监听。
    let v = initialize_result("s", "1.0", None);
    assert_eq!(v["capabilities"]["tools"]["listChanged"], false);
    assert_eq!(v["serverInfo"]["name"], "s");
}

// ---------- HTTP 适配 ----------

#[test]
fn get_is_rejected_with_405() {
    let mut r = post("");
    r.method = "GET".to_string();
    let res = serve_http(&r, |_| Ok(json!({})));
    assert_eq!(res.code, 405);
    assert_eq!(body_of(&res)["error"]["code"], code::INVALID_REQUEST);
}

#[test]
fn delete_is_rejected_with_405() {
    let mut r = post("");
    r.method = "DELETE".to_string();
    let res = serve_http(&r, |_| Ok(json!({})));
    assert_eq!(res.code, 405);
}

#[test]
fn broken_json_is_400() {
    let res = serve_http(&post("{oops"), |_| Ok(json!({})));
    assert_eq!(res.code, 400);
    assert_eq!(body_of(&res)["error"]["code"], code::PARSE_ERROR);
}

#[test]
fn normal_request_gets_200_and_keeps_the_id() {
    let res = serve_http(
        &post(r#"{"jsonrpc":"2.0","id":"abc","method":"ping"}"#),
        |_| Ok(json!({})),
    );
    assert_eq!(res.code, 200);
    let v = body_of(&res);
    assert_eq!(v["id"], "abc");
    assert_eq!(v["jsonrpc"], "2.0");
    assert_eq!(v["result"], json!({}));
}

#[test]
fn notification_gets_202_with_empty_body() {
    let res = serve_http(
        &post(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#),
        |_| Ok(json!({})),
    );
    assert_eq!(res.code, 202);
    assert!(res.body.is_empty());
}

#[test]
fn dispatch_error_becomes_a_jsonrpc_error_with_the_same_id() {
    let res = serve_http(
        &post(r#"{"jsonrpc":"2.0","id":9,"method":"nope"}"#),
        |_| Err(RpcError::method_not_found("nope")),
    );
    assert_eq!(res.code, 200);
    let v = body_of(&res);
    assert_eq!(v["id"], 9);
    assert_eq!(v["error"]["code"], code::METHOD_NOT_FOUND);
}

#[test]
fn dispatch_error_on_a_notification_stays_silent() {
    let res = serve_http(
        &post(r#"{"jsonrpc":"2.0","method":"nope"}"#),
        |_| Err(RpcError::method_not_found("nope")),
    );
    assert_eq!(res.code, 202);
    assert!(res.body.is_empty());
}

// ---------- 结果形状 ----------

#[test]
fn tool_result_marks_business_failure_as_is_error() {
    let v = tool_result("炸了", true);
    assert_eq!(v["isError"], true);
    assert_eq!(v["content"][0]["type"], "text");
    assert_eq!(v["content"][0]["text"], "炸了");
}

#[test]
fn tools_list_is_wrapped_under_tools_key() {
    let v = tools_list_result(vec![json!({"name": "a"})]);
    assert_eq!(v["tools"][0]["name"], "a");
}

#[test]
fn error_response_carries_optional_data() {
    let e = RpcError::invalid_params("缺 name").with_data(json!({"field": "name"}));
    let v = error_response(Some(&json!(1)), &e);
    assert_eq!(v["error"]["data"]["field"], "name");
}

#[test]
fn str_param_reports_the_missing_key() {
    let r = parse_request(r#"{"jsonrpc":"2.0","id":1,"method":"x","params":{}}"#).unwrap();
    let e = r.str_param("name").unwrap_err();
    assert_eq!(e.code, code::INVALID_PARAMS);
    assert!(e.message.contains("name"));
}
