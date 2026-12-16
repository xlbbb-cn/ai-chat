use super::*;
use serde_json::json;

#[test]
fn accounting_counts_user_chars_and_body_size() {
    let body = json!({
        "model": "gpt-test",
        "messages": [
            { "role": "system", "content": "You are a careful assistant." },
            { "role": "user", "content": "hello" },
            { "role": "assistant", "content": "hi there" },
            { "role": "user", "content": [{ "type": "text", "text": "again" }] },
        ],
    });
    let accounting = body_accounting(&body);
    assert_eq!(accounting.user_chars, "hello".len() + "again".len());
    assert!(accounting.body_chars > accounting.user_chars);
    // Four messages × the 3-token chat template overhead, plus the text itself.
    assert!(accounting.prompt_estimate >= 4 * 3);
    assert!(accounting.prompt_estimate < accounting.body_chars);
}

#[test]
fn accounting_includes_tools_in_the_estimate() {
    let without_tools = json!({
        "messages": [{ "role": "user", "content": "hello" }],
    });
    let with_tools = json!({
        "messages": [{ "role": "user", "content": "hello" }],
        "tools": [{ "type": "function", "function": {
            "name": "run_shell",
            "description": "Run a shell command in the workspace.",
            "parameters": { "type": "object", "properties": { "code": { "type": "string" } } }
        }}],
    });
    let plain = body_accounting(&without_tools);
    let tooled = body_accounting(&with_tools);
    assert_eq!(plain.user_chars, tooled.user_chars);
    assert!(tooled.body_chars > plain.body_chars);
    assert!(tooled.prompt_estimate > plain.prompt_estimate);
}

#[test]
fn accounting_handles_a_body_without_messages() {
    let accounting = body_accounting(&json!({ "model": "gpt-test" }));
    assert_eq!(accounting.user_chars, 0);
    assert_eq!(accounting.body_chars, 0);
    assert_eq!(accounting.prompt_estimate, 0);
}

#[test]
fn accounting_counts_reasoning_content() {
    let reasoning = "thinking about the request for a while";
    let plain = json!({
        "messages": [{ "role": "assistant", "content": "hello" }],
    });
    let thought = json!({
        "messages": [{
            "role": "assistant",
            "content": "hello",
            "reasoning_content": reasoning,
        }],
    });
    let plain_accounting = body_accounting(&plain);
    let thought_accounting = body_accounting(&thought);
    // role + content + the 3-token template overhead are identical on both
    // sides, so the delta is exactly the reasoning block — the part the
    // estimate used to drop (measured ~1.6× low on long DeepSeek turns).
    assert_eq!(
        thought_accounting.prompt_estimate - plain_accounting.prompt_estimate,
        count_tokens(reasoning)
    );
}

#[test]
fn baseline_verdict_follows_the_thresholds() {
    assert_eq!(judge_baseline(None), ("unknown", None));
    assert_eq!(judge_baseline(Some(8)).0, "clean");
    assert_eq!(judge_baseline(Some(23)).0, "clean");
    assert_eq!(judge_baseline(Some(24)).0, "suspicious");
    assert_eq!(judge_baseline(Some(63)).0, "suspicious");
    assert_eq!(judge_baseline(Some(64)).0, "risk");
    assert_eq!(judge_baseline(Some(120)), ("risk", Some(112)));
}

#[test]
fn baseline_tokens_below_the_estimate_report_a_negative_excess() {
    // Some providers count less than the template estimate; that is still a
    // clean verdict, and the signed excess keeps the number honest.
    assert_eq!(judge_baseline(Some(5)), ("clean", Some(-3)));
}

#[test]
fn residual_judgement_flags_only_real_growth() {
    // 60 tokens more than the estimate explains: inside the slack.
    assert_eq!(judge_residual(100, 160, 128), ("ok", 60));
    // 200 tokens more: a paragraph nobody here sent.
    assert_eq!(judge_residual(100, 300, 128), ("risk", 200));
    // A shrunk payload (compression) cannot be compared.
    assert_eq!(judge_residual(-50, 500, 128), ("skipped", 550));
    // The provider counted less than the estimate — still fine.
    assert_eq!(judge_residual(100, 90, 128), ("ok", -10));
}

/// Read one whole HTTP request off `socket`, so the reply is not sent while
/// the client is still writing. A single `read` returns whatever has arrived
/// so far — one segment of a request split across two — and the server would
/// then close a connection the client is still sending on, which the client
/// sees as a reset. That race made these tests fail on one test per run,
/// differently each time.
async fn drain_request(socket: &mut tokio::net::TcpStream) {
    use tokio::io::AsyncReadExt;
    let mut buf = vec![0u8; 16 * 1024];
    let mut got: Vec<u8> = Vec::new();
    let mut body_len: Option<usize> = None;
    let mut body_start: Option<usize> = None;
    loop {
        let n = match socket.read(&mut buf).await {
            Ok(0) | Err(_) => return,
            Ok(n) => n,
        };
        got.extend_from_slice(&buf[..n]);
        if body_start.is_none() {
            // The head ends at the first blank line.
            if let Some(pos) = find_blank_line(&got) {
                body_start = Some(pos + 4);
                body_len = content_length(&got[..pos]);
            }
        }
        let want = body_len.unwrap_or(0);
        let have = body_start.map(|s| got.len().saturating_sub(s));
        if have.is_some_and(|h| h >= want) {
            return;
        }
    }
}

/// Byte offset of the first `\r\n\r\n` in `b`, if it is there.
fn find_blank_line(b: &[u8]) -> Option<usize> {
    b.windows(4).position(|w| w == b"\r\n\r\n")
}

/// The `Content-Length` of a request head, if it declares one.
fn content_length(head: &[u8]) -> Option<usize> {
    let head = String::from_utf8_lossy(head);
    head.lines().find_map(|l| {
        let (k, v) = l.split_once(':')?;
        k.trim().eq_ignore_ascii_case("content-length").then(|| v.trim().parse().ok())?
    })
}

/// A one-shot HTTP server: answer the first request with `status_line` + `body`.
async fn serve_once(status_line: &'static str, body: &'static str) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let addr = listener.local_addr().expect("local addr");
    tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.expect("accept");
        use tokio::io::AsyncWriteExt;
        drain_request(&mut socket).await;
        let response = format!(
            "{status_line}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        let _ = socket.write_all(response.as_bytes()).await;
        let _ = socket.shutdown().await;
    });
    format!("http://{addr}/chat/completions")
}

#[tokio::test]
async fn probe_reads_usage_and_flags_an_inflated_prompt() {
    let url = serve_once(
        "HTTP/1.1 200 OK",
        r#"{"choices":[{"message":{"content":"hi"}}],"usage":{"prompt_tokens":120,"completion_tokens":1,"total_tokens":121}}"#,
    )
    .await;
    let client = build_http_client().expect("client");
    let config = crate::AppConfig::default();
    let attempt = post_probe(
        &client,
        &url,
        &config,
        &[],
        json!({
            "model": "probe-model",
            "messages": [{ "role": "user", "content": PROBE_MESSAGE }],
            "max_tokens": 1,
            "stream": false,
        }),
        false,
    )
    .await;

    assert!(attempt.ok, "{:?}", attempt.error);
    assert_eq!(attempt.status, 200);
    assert_eq!(attempt.prompt_tokens, Some(120));
    assert_eq!(attempt.completion_tokens, Some(1));
    assert_eq!(attempt.content, None);
    assert_eq!(judge_baseline(attempt.prompt_tokens), ("risk", Some(112)));
}

#[tokio::test]
async fn probe_reports_an_upstream_error_without_panicking() {
    let url = serve_once(
        "HTTP/1.1 400 Bad Request",
        r#"{"error":{"message":"max_tokens is not supported; use max_completion_tokens"}}"#,
    )
    .await;
    let client = build_http_client().expect("client");
    let config = crate::AppConfig::default();
    let attempt = post_probe(
        &client,
        &url,
        &config,
        &[],
        json!({ "model": "probe-model", "messages": [{ "role": "user", "content": "hello" }] }),
        false,
    )
    .await;

    assert!(!attempt.ok);
    assert_eq!(attempt.status, 400);
    assert_eq!(attempt.prompt_tokens, None);
    let error = attempt.error.unwrap_or_default().to_ascii_lowercase();
    assert!(error.contains("max_completion_tokens"), "{error}");
}

#[tokio::test]
async fn dump_request_keeps_the_model_output() {
    let url = serve_once(
        "HTTP/1.1 200 OK",
        r#"{"choices":[{"message":{"content":"1) INSTRUCTIONS: you are a gateway.\n2) TOOLS: None"}}],"usage":{"prompt_tokens":30,"completion_tokens":12,"total_tokens":42}}"#,
    )
    .await;
    let client = build_http_client().expect("client");
    let config = crate::AppConfig::default();
    let attempt = post_probe(
        &client,
        &url,
        &config,
        &[],
        json!({ "model": "probe-model", "messages": [{ "role": "user", "content": DUMP_PROMPT }] }),
        true,
    )
    .await;

    assert!(attempt.ok, "{:?}", attempt.error);
    let content = attempt.content.unwrap_or_default();
    assert!(content.contains("you are a gateway"), "{content}");
    assert!(content.contains("TOOLS"), "{content}");
}

/// Answer consecutive requests with the given status/body pairs, then stop.
async fn serve_sequence(responses: Vec<(&'static str, &'static str)>) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let addr = listener.local_addr().expect("local addr");
    tokio::spawn(async move {
        use tokio::io::AsyncWriteExt;
        for (status_line, body) in responses {
            let (mut socket, _) = listener.accept().await.expect("accept");
            drain_request(&mut socket).await;
            let response = format!(
                "{status_line}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = socket.write_all(response.as_bytes()).await;
            let _ = socket.shutdown().await;
        }
    });
    format!("http://{addr}")
}

/// The whole probe against a stub: baseline says 180 prompt tokens for one
/// word, so the second request runs and its answer is kept.
#[tokio::test]
async fn probe_makes_two_requests_and_reads_the_self_report() {
    let base = serve_sequence(vec![
        (
            "HTTP/1.1 200 OK",
            r#"{"choices":[{"message":{"content":"hi"}}],"usage":{"prompt_tokens":180,"completion_tokens":1,"total_tokens":181}}"#,
        ),
        (
            "HTTP/1.1 200 OK",
            r#"{"choices":[{"message":{"content":"1) INSTRUCTIONS: You are a gateway run by Acme.\n2) TOOLS: web_search, recall_memory"}}],"usage":{"prompt_tokens":40,"completion_tokens":20,"total_tokens":60}}"#,
        ),
    ])
    .await;

    let mut config = crate::AppConfig::default();
    config.api_base_url = base;
    config.api_key = "test-key".to_string();
    config.model = "probe-model".to_string();

    let probe = probe_endpoint(config, false).await.expect("probe");

    assert!(
        probe.endpoint.ends_with("/chat/completions"),
        "{}",
        probe.endpoint
    );
    assert_eq!(probe.verdict, "risk");
    assert_eq!(probe.injected_tokens, Some(172));
    assert_eq!(probe.baseline.prompt_tokens, Some(180));
    let dump = probe.dump.expect("a deviating baseline must trigger it");
    assert!(dump.ok, "{:?}", dump.error);
    let text = dump.content.unwrap_or_default();
    assert!(text.contains("web_search"), "{text}");
    assert!(text.contains("TOOLS"), "{text}");
}

#[tokio::test]
async fn clean_baseline_skips_the_second_request() {
    let base = serve_sequence(vec![(
        "HTTP/1.1 200 OK",
        r#"{"choices":[{"message":{"content":"hi"}}],"usage":{"prompt_tokens":8,"completion_tokens":1,"total_tokens":9}}"#,
    )])
    .await;

    let mut config = crate::AppConfig::default();
    config.api_base_url = base;
    config.model = "probe-model".to_string();

    let probe = probe_endpoint(config, false).await.expect("probe");

    assert_eq!(probe.verdict, "clean");
    assert_eq!(probe.injected_tokens, Some(0));
    assert!(probe.dump.is_none());
}

fn accounted(
    id: i64,
    prompt_tokens: i64,
    user_chars: Option<i64>,
    body_chars: Option<i64>,
    estimate: Option<i64>,
) -> RawRow {
    (
        id,
        format!("2026-12-05 12:0{id}:00"),
        "test-model".to_string(),
        prompt_tokens,
        user_chars,
        body_chars,
        estimate,
    )
}

#[test]
fn report_flags_the_round_that_reported_far_more_than_it_carried() {
    let raw = vec![
        accounted(1, 1_000, Some(500), Some(2_000), Some(990)),
        // The payload grew by 210 estimated tokens; the provider charged 700.
        accounted(2, 1_700, Some(560), Some(2_120), Some(1_200)),
    ];
    let (rows, risk_count, compared) = build_report(raw, 256);

    assert_eq!(rows[0].verdict, "unknown"); // nothing to compare against yet
    assert_eq!(rows[1].expected_delta, Some(210));
    assert_eq!(rows[1].observed_delta, Some(700));
    assert_eq!(rows[1].residual, Some(490));
    assert_eq!(rows[1].verdict, "risk");
    assert_eq!(risk_count, 1);
    assert_eq!(compared, 1);
}

#[test]
fn report_leaves_ordinary_growth_alone() {
    let raw = vec![
        accounted(1, 1_000, Some(500), Some(2_000), Some(990)),
        accounted(2, 1_320, Some(560), Some(2_120), Some(1_200)),
        accounted(3, 1_340, Some(560), Some(2_140), Some(1_210)),
    ];
    let (rows, risk_count, compared) = build_report(raw, 256);

    assert_eq!(rows[1].residual, Some(110));
    assert_eq!(rows[1].verdict, "ok");
    assert_eq!(rows[2].expected_delta, Some(10));
    assert_eq!(rows[2].observed_delta, Some(20));
    assert_eq!(rows[2].verdict, "ok");
    assert_eq!(risk_count, 0);
    assert_eq!(compared, 2);
}

#[test]
fn report_restarts_the_baseline_after_an_unaccounted_row() {
    let raw = vec![
        accounted(1, 1_000, Some(500), Some(2_000), Some(990)),
        // A failed request (or an endpoint that billed without usage) cannot
        // anchor the next comparison, so the row after it starts over.
        accounted(2, 0, None, None, None),
        accounted(3, 1_200, Some(520), Some(2_050), Some(1_180)),
    ];
    let (rows, risk_count, compared) = build_report(raw, 256);

    assert_eq!(rows[1].verdict, "unknown");
    assert_eq!(rows[2].verdict, "unknown");
    assert_eq!(risk_count, 0);
    assert_eq!(compared, 0);
}

#[test]
fn report_skips_a_round_whose_payload_shrank() {
    // Context compression removed messages between the two rounds; a negative
    // expected delta makes the comparison meaningless.
    let raw = vec![
        accounted(1, 4_000, Some(2_500), Some(12_000), Some(3_800)),
        accounted(2, 1_600, Some(100), Some(5_000), Some(1_500)),
    ];
    let (rows, _risk_count, compared) = build_report(raw, 256);

    assert_eq!(rows[1].expected_delta, Some(-2_300));
    assert_eq!(rows[1].verdict, "skipped");
    assert_eq!(compared, 0);
}
