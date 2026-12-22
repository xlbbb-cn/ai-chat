//! Unit + integration tests for the plugin system.
//!
//! The pure layers (topics, manifest, tool-name mapping, bus correlation) run
//! everywhere. The end-to-end test drives a real child process through the same
//! code path the app uses (`PluginHost::call` → bus → instance → reply); it is
//! skipped when no `node` is on PATH, so a machine without a JS runtime still
//! gets a green suite.

use super::*;
use serde_json::json;
use std::time::Duration;

// ─── Topics ──────────────────────────────────────────────────────────────────
// Matching — wildcards and case — is grammar and is tested in
// `crate::topic::tests`, next to the one implementation. What is checked here is
// this bus's own character policy.

#[test]
fn normalize_topic_rejects_junk() {
    assert_eq!(
        bus::normalize_topic(" Clock/Tick ", false).unwrap(),
        "clock/tick"
    );
    assert!(bus::normalize_topic("", false).is_err());
    assert!(bus::normalize_topic("clock//tick", false).is_err());
    assert!(bus::normalize_topic("clock/*", false).is_err());
    assert!(bus::normalize_topic("clock/+", false).is_err());
    assert_eq!(bus::normalize_topic("clock/+", true).unwrap(), "clock/+");
    assert!(bus::normalize_topic("bad level/x", false).is_err());
}

// ─── Manifest ────────────────────────────────────────────────────────────────

#[test]
fn manifest_defaults_are_conservative() {
    let manifest: PluginManifest =
        serde_json::from_str(r#"{"name":"Echo","entry":"server.js"}"#).unwrap();
    assert!(manifest.enabled);
    assert!(manifest.auto_start);
    assert_eq!(manifest.instance_count(), 1);
    assert_eq!(manifest.resolved_runtime(), PluginRuntime::Node);
    assert_eq!(
        manifest.call_timeout(),
        Duration::from_millis(DEFAULT_CALL_TIMEOUT_MS)
    );
    assert_eq!(manifest.effective_subscriptions(), vec!["/#".to_string()]);
}

#[test]
fn instance_count_is_clamped() {
    let mut manifest = PluginManifest {
        id: "x".to_string(),
        name: "X".to_string(),
        version: String::new(),
        description: String::new(),
        runtime: PluginRuntime::Node,
        command: String::new(),
        args: vec![],
        entry: "server.js".to_string(),
        env: Default::default(),
        instances: 0,
        enabled: true,
        auto_start: true,
        call_timeout_ms: 0,
        tools: vec![],
        subscriptions: vec![],
        source: String::new(),
        ..Default::default()
    };
    assert_eq!(manifest.instance_count(), 1);
    manifest.instances = 99;
    assert_eq!(manifest.instance_count(), MAX_INSTANCES_PER_PLUGIN);
}

#[test]
fn manifest_needs_an_entry_or_a_command() {
    let manifest: PluginManifest = serde_json::from_str(r#"{"name":"Empty"}"#).unwrap();
    assert!(manifest.validate().is_err());

    let unknown_runtime: PluginManifest =
        serde_json::from_str(r#"{"name":"X","entry":"main.rb"}"#).unwrap();
    assert_eq!(unknown_runtime.resolved_runtime(), PluginRuntime::Auto);
    assert!(unknown_runtime.validate().is_err());
}

#[test]
fn toolbar_menus_parse_and_are_sanitised() {
    let manifest: PluginManifest = serde_json::from_str(
        r#"{
            "name":"Dash","entry":"server.js",
            "menus":[
                {"label":"  Dashboard  ","title":"Open the dashboard","icon":"globe",
                 "items":[{"label":" Open ","action":{"type":"url","url":"https://example.com"}}]},
                {"label":"","items":[{"label":"x","action":{"type":"plugin"}}]},
                {"label":"Empty","items":[{"label":"  ","action":{"type":"plugin"}}]},
                {"label":"Files","items":[
                    {"label":"Report","action":{"type":"file","path":"reports/index.html","mode":"reveal"}},
                    {"label":"Panel","action":{"type":"panel","panel":"tools"}},
                    {"label":"Settings","action":{"type":"plugin"}}
                ]}
            ]
        }"#,
    )
    .unwrap();
    let menus = manifest.toolbar_menus();
    // The empty-label menu and the empty-label item are dropped, not fatal.
    assert_eq!(menus.len(), 2);
    assert_eq!(menus[0].label, "Dashboard");
    assert_eq!(menus[0].icon, "globe");
    assert_eq!(menus[0].items.len(), 1);
    assert_eq!(menus[0].items[0].label, "Open");
    match &menus[0].items[0].action {
        PluginMenuAction::Url { url } => assert_eq!(url, "https://example.com"),
        other => panic!("expected url action, got {other:?}"),
    }
    assert_eq!(menus[1].items.len(), 3);
    match &menus[1].items[0].action {
        PluginMenuAction::File { path, mode } => {
            assert_eq!(path, "reports/index.html");
            assert_eq!(mode, "reveal");
        }
        other => panic!("expected file action, got {other:?}"),
    }
    // A manifest without menus stays empty: old manifests load unchanged.
    let legacy: PluginManifest =
        serde_json::from_str(r#"{"name":"Echo","entry":"server.js"}"#).unwrap();
    assert!(legacy.toolbar_menus().is_empty());
}

#[test]
fn toolbar_menu_counts_and_lengths_are_capped() {
    let mut manifest = PluginManifest::default();
    manifest.menus = (0..(MAX_PLUGIN_MENUS + 3))
        .map(|i| PluginMenu {
            label: format!("Menu {i}"),
            title: String::new(),
            icon: String::new(),
            items: (0..(MAX_PLUGIN_MENU_ITEMS + 2))
                .map(|_| PluginMenuItem {
                    label: "x".repeat(MAX_PLUGIN_MENU_LABEL_CHARS + 5),
                    title: String::new(),
                    action: PluginMenuAction::Plugin,
                })
                .collect(),
        })
        .collect();
    let menus = manifest.toolbar_menus();
    assert_eq!(menus.len(), MAX_PLUGIN_MENUS);
    assert_eq!(menus[0].items.len(), MAX_PLUGIN_MENU_ITEMS);
    assert_eq!(
        menus[0].items[0].label.chars().count(),
        MAX_PLUGIN_MENU_LABEL_CHARS
    );
}

/// A `page` item opens the plugin's own `config_page`; a plugin without one
/// would get a button that does nothing, so the sanitizer drops the item the
/// same way it drops an empty label.
#[test]
fn page_menu_items_require_a_config_page() {
    let without: PluginManifest = serde_json::from_str(
        r#"{"name":"Plain","entry":"server.js",
            "menus":[{"label":"Dash","items":[
                {"label":"Settings","action":{"type":"page"}},
                {"label":"Panel","action":{"type":"panel","panel":"tools"}}
            ]}]}"#,
    )
    .unwrap();
    let menus = without.toolbar_menus();
    assert_eq!(menus.len(), 1);
    assert_eq!(menus[0].items.len(), 1);
    assert!(matches!(menus[0].items[0].action, PluginMenuAction::Panel { .. }));

    let with: PluginManifest = serde_json::from_str(
        r#"{"name":"Paged","entry":"server.js","config_page":"page.html",
            "menus":[{"label":"Dash","items":[
                {"label":"Settings","action":{"type":"page"}}
            ]}]}"#,
    )
    .unwrap();
    let menus = with.toolbar_menus();
    assert_eq!(menus[0].items.len(), 1);
    assert!(matches!(menus[0].items[0].action, PluginMenuAction::Page));
}

/// A plugin folder with one manifest; the folder's files are the test's own.
fn page_plugin(dir: &Path, config_page: &str) -> Plugin {
    Plugin {
        workspace: dir.to_path_buf(),
        dir: dir.to_path_buf(),
        manifest: PluginManifest {
            id: "paged".to_string(),
            name: "Paged".to_string(),
            config_page: config_page.to_string(),
            ..Default::default()
        },
    }
}

/// `config_page` is resolved inside the plugin folder and nowhere else.
#[test]
fn page_relative_stays_inside_the_plugin_folder() {
    let root = std::env::temp_dir().join(format!("ai-chat-plugin-page-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("ui")).unwrap();
    std::fs::write(root.join("ui").join("page.html"), "<h1>Settings</h1>").unwrap();
    std::fs::write(root.join("notes.txt"), "notes").unwrap();

    // A nested page keeps its folder, and a leading slash is normalised away
    // rather than read as an absolute path.
    assert_eq!(
        page::page_relative(&page_plugin(&root, "ui/page.html")).unwrap(),
        "ui/page.html"
    );
    assert_eq!(
        page::page_relative(&page_plugin(&root, "/ui/page.html")).unwrap(),
        "ui/page.html"
    );

    // Everything that could leave the folder, or is not an HTML document, is
    // refused before a URL is ever built.
    for bad in [
        "",
        "../outside.html",
        "ui/../../outside.html",
        "C:\\Windows\\page.html",
        "notes.txt",
        "missing.html",
    ] {
        assert!(
            page::page_relative(&page_plugin(&root, bad)).is_err(),
            "accepted {bad:?}"
        );
    }
    let _ = std::fs::remove_dir_all(&root);
}

/// The page starts from the same payload the form shows: effective values with
/// every `secret` field masked and named, so echoing the mask back keeps the
/// stored secret (`config::validate`).
#[test]
fn page_values_mask_declared_secrets() {
    let root =
        std::env::temp_dir().join(format!("ai-chat-plugin-page-values-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(
        root.join("config.schema.yaml"),
        "title: Paged\nsections:\n  - key: main\n    fields:\n      - key: token\n        type: secret\n      - key: mode\n        type: text\n        default: fast\n      - key: level\n        type: text\n",
    )
    .unwrap();
    std::fs::write(root.join("config.yaml"), "token: hunter2\nlevel: loud\n").unwrap();

    let (values, secrets) = page::page_values(&page_plugin(&root, "page.html"));
    let object = values.as_object().expect("an object");
    assert_eq!(object["token"], serde_json::json!(config::SECRET_MASK));
    assert_eq!(object["mode"], serde_json::json!("fast"));
    assert_eq!(object["level"], serde_json::json!("loud"));
    assert_eq!(secrets, vec!["token".to_string()]);
    let _ = std::fs::remove_dir_all(&root);
}

/// Every plugin page shares one scheme origin, so the token in the URL is what
/// keeps one plugin's page inside its own folder.
#[test]
fn page_tokens_name_one_plugin_folder() {
    let host = PluginHost::new(None);
    let alpha = host.page_token("alpha", Path::new("/tmp/alpha"));
    assert_eq!(alpha, host.page_token("alpha", Path::new("/tmp/alpha")));
    let beta = host.page_token("beta", Path::new("/tmp/beta"));
    assert_ne!(alpha, beta);
    assert_eq!(host.page_dir(&alpha), Some(PathBuf::from("/tmp/alpha")));
    assert_eq!(host.page_dir("not-a-token"), None);
    // A plugin that moved gets a new token; the old one stops resolving.
    let moved = host.page_token("alpha", Path::new("/tmp/alpha-moved"));
    assert_ne!(alpha, moved);
    assert_eq!(host.page_dir(&alpha), None);
    assert_eq!(host.page_dir(&moved), Some(PathBuf::from("/tmp/alpha-moved")));
    host.clear_page_tokens();
    assert_eq!(host.page_dir(&moved), None);
}

/// The URL prefix and the CSP source come from one function, so they cannot
/// drift apart — and the policy names the origin, never `'self'`.
#[test]
fn page_url_and_policy_share_one_origin() {
    let origin = page::page_origin();
    assert_eq!(
        page::page_url("tok", "ui/page.html"),
        format!("{origin}/tok/ui/page.html")
    );
    let csp = page::page_csp(&[]);
    assert!(
        csp.starts_with(&format!("default-src {origin}")),
        "csp: {csp}"
    );
    assert!(csp.contains(&format!("connect-src {origin}")), "csp: {csp}");
    // The sandbox drops `allow-same-origin`, so the frame's origin is opaque
    // and `'self'` would match nothing there.
    assert!(!csp.contains("'self'"), "csp: {csp}");
}

/// With no `page_connect`, the policy is byte for byte what it always was:
/// the allowlist widens `connect-src` and nothing else, so a plugin that asks
/// for no service keeps the frame shut.
#[test]
fn page_policy_is_unchanged_without_page_connect() {
    let origin = page::page_origin();
    let expected = [
        format!("default-src {origin}"),
        format!("script-src {origin} 'unsafe-inline'"),
        format!("style-src {origin} 'unsafe-inline'"),
        format!("img-src {origin} data: blob:"),
        format!("media-src {origin} data: blob:"),
        format!("font-src {origin} data:"),
        format!("connect-src {origin}"),
        format!("base-uri {origin}"),
        "form-action 'none'".to_string(),
        "frame-src 'none'".to_string(),
        "object-src 'none'".to_string(),
    ]
    .join("; ");
    assert_eq!(page::page_csp(&[]), expected);
    // An entry that does not survive normalisation must not widen it either.
    assert_eq!(
        page::page_csp(&["https://example.com:443".to_string()]),
        expected
    );
}

/// `page_connect` is a security boundary: loopback host, explicit port, no
/// path — and what it keeps is normalised, deduplicated and capped.
#[test]
fn page_connect_keeps_loopback_services_only() {
    let (accepted, rejected) = page::page_connects(&[
        "http://127.0.0.1:8766".to_string(),
        // A trailing slash is the same address, not a second one.
        "http://127.0.0.1:8766/".to_string(),
        "WS://LocalHost:8767".to_string(),
        "ws://[::1]:8767".to_string(),
        "https://example.com:443".to_string(),
        "http://127.0.0.1".to_string(),
        "http://localhost:8766/api".to_string(),
        "file:///etc/passwd".to_string(),
        "ftp://127.0.0.1:21".to_string(),
        "http://user@127.0.0.1:80".to_string(),
        "http://127.0.0.1:0".to_string(),
    ]);
    assert_eq!(
        accepted,
        vec![
            "http://127.0.0.1:8766".to_string(),
            "ws://localhost:8767".to_string(),
            "ws://[::1]:8767".to_string(),
        ]
    );
    assert_eq!(rejected.len(), 7, "every refusal carries a reason: {rejected:?}");
    let expected = format!(
        "connect-src {} http://127.0.0.1:8766 ws://localhost:8767 ws://[::1]:8767",
        page::page_origin()
    );
    assert!(page::page_csp(&accepted).contains(&expected));
    // Nothing in an entry can smuggle policy text of its own.
    let (injected, _) = page::page_connects(&["http://127.0.0.1:8766; script-src *".to_string()]);
    assert!(injected.is_empty(), "injected: {injected:?}");
    // Past the cap the rest is reported, not silently dropped.
    let (many, capped) = page::page_connects(&[
        "http://127.0.0.1:1".to_string(),
        "http://127.0.0.1:2".to_string(),
        "http://127.0.0.1:3".to_string(),
        "http://127.0.0.1:4".to_string(),
        "http://127.0.0.1:5".to_string(),
    ]);
    assert_eq!(many.len(), page::MAX_PAGE_CONNECTS);
    assert_eq!(capped.len(), 1);
}

/// The panel saves a *section*, so what lands on disk must keep everything the
/// form never showed (tools, description, id) — and a plugin that keeps the
/// bridge closed must not grow an `ipc` block it never asked for.
#[test]
fn saving_the_ipc_block_touches_nothing_else() {
    let root = std::env::temp_dir().join(format!("ai-chat-plugin-ipc-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let manifest: PluginManifest = serde_json::from_str(
        r#"{"id":"clock","name":"Clock","entry":"server.js","description":"Ticks",
            "tools":[{"name":"now","description":"The time"}]}"#,
    )
    .unwrap();
    save_plugin(&root, &manifest).expect("the manifest is written");
    let path = plugins_dir(&root).join("clock").join("plugin.json");

    // A closed policy leaves no block behind: the file stays as it was.
    save_plugin_ipc(&root, "clock", &bridge::IpcPolicy::default()).expect("a closed policy saves");
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(!text.contains("\"ipc\""), "{text}");

    // An open one appears, and the rest of the manifest survives the save.
    let mut open = bridge::IpcPolicy::default();
    open.enabled = true;
    open.allow = vec!["chat.*".to_string()];
    open.turns = true;
    save_plugin_ipc(&root, "clock", &open).expect("an open policy saves");
    let registry = load_plugins(&root);
    let plugin = registry.get("clock").expect("the plugin is still there");
    assert_eq!(plugin.manifest.ipc, open);
    assert_eq!(plugin.manifest.description, "Ticks");
    assert_eq!(plugin.manifest.tools.len(), 1);

    // An unknown id is an error, not a new plugin folder on disk.
    assert!(save_plugin_ipc(&root, "nope", &open).is_err());
    assert!(!plugins_dir(&root).join("nope").exists());
    let _ = std::fs::remove_dir_all(&root);
}

// ─── Tool names ──────────────────────────────────────────────────────────────

#[test]
fn adapted_tool_names_are_stable_and_reversible() {
    assert_eq!(adapt_tool_name("clock", "now"), "plugin_clock_now");
    assert_eq!(
        adapt_tool_name("My Plugin", "Get-Time"),
        "plugin_my_plugin_get_time"
    );
    assert_eq!(slugify_segment("  a  b  "), "a_b");

    let registry = PluginRegistry {
        plugins: vec![Plugin {
            workspace: PathBuf::from("."),
            dir: PathBuf::from(".data/plugins/clock"),
            manifest: PluginManifest {
                id: "clock".to_string(),
                name: "Clock".to_string(),
                version: "1.0.0".to_string(),
                description: String::new(),
                runtime: PluginRuntime::Node,
                command: String::new(),
                args: vec![],
                entry: "server.js".to_string(),
                env: Default::default(),
                instances: 1,
                enabled: true,
                auto_start: true,
                call_timeout_ms: 1_000,
                tools: vec![PluginTool {
                    name: "now".to_string(),
                    description: "Current time".to_string(),
                    parameters: json!({"type":"object","properties":{}}),
                    topic: "clock".to_string(),
                }],
                subscriptions: vec!["clock/#".to_string()],
                source: String::new(),
                ..Default::default()
            },
        }],
        issues: vec![],
    };

    let (plugin, tool) = registry.resolve_adapted("plugin_clock_now").unwrap();
    assert_eq!(plugin.id(), "clock");
    assert_eq!(tool.name, "now");
    assert!(registry.resolve_adapted("plugin_clock_later").is_none());
    assert!(registry.resolve_adapted("plugin").is_none());

    let tools = tool::adapted_tools(&registry);
    assert_eq!(tools.len(), 1);
    assert_eq!(tools[0]["function"]["name"], "plugin_clock_now");
}

// ─── Bus ─────────────────────────────────────────────────────────────────────

#[tokio::test]
async fn bus_correlates_one_reply_per_request() {
    let bus = PluginBus::new();
    let pending = bus.begin("echo", "echo#0", "echo", "echo").unwrap();
    assert_eq!(bus.pending_len(), 1);
    let record = bus
        .complete(
            &pending.id,
            Reply {
                ok: true,
                result: json!("hi"),
                error: None,
            },
        )
        .expect("reply resolves the request");
    assert_eq!(record.kind, bus::BusKind::Reply);
    assert_eq!(record.tool.as_deref(), Some("echo"));
    assert_eq!(bus.pending_len(), 0);
    // A duplicate reply is not a second completion.
    assert!(bus
        .complete(
            &pending.id,
            Reply {
                ok: true,
                result: json!("again"),
                error: None
            }
        )
        .is_none());
    assert_eq!(pending.rx.await.unwrap().result, json!("hi"));
    assert!(bus
        .records(0)
        .iter()
        .any(|record| record.kind == bus::BusKind::Request));
}

#[tokio::test]
async fn bus_expire_removes_the_slot() {
    let bus = PluginBus::new();
    let pending = bus.begin("echo", "echo#0", "echo", "echo").unwrap();
    let record = bus.expire(&pending.id).expect("timeout is recorded");
    assert_eq!(record.kind, bus::BusKind::Timeout);
    assert_eq!(bus.pending_len(), 0);
    // The sender is dropped, so the waiter sees a closed channel.
    assert!(pending.rx.await.is_err());
}

/// The path nothing else covers: the future that owns the request is dropped
/// without a reply — a cancelled turn, a torn-down task.
#[test]
fn a_dropped_request_gives_its_slot_back() {
    let bus = PluginBus::new();
    {
        let pending = bus.begin("echo", "echo#0", "echo", "echo").unwrap();
        let _guard = bus.guard(&pending);
        assert_eq!(bus.pending_len(), 1);
    }
    assert_eq!(bus.pending_len(), 0);
    // The drop is recorded as a timeout, so the audit ring explains the gap.
    assert!(bus
        .records(0)
        .iter()
        .any(|record| record.kind == bus::BusKind::Timeout));
}

#[test]
fn a_resolved_request_is_not_expired_twice() {
    let bus = PluginBus::new();
    let pending = bus.begin("echo", "echo#0", "echo", "echo").unwrap();
    {
        let _guard = bus.guard(&pending);
        assert!(bus
            .complete(
                &pending.id,
                Reply {
                    ok: true,
                    result: json!("hi"),
                    error: None,
                },
            )
            .is_some());
    }
    // Request + Reply, and no third record from the guard.
    assert_eq!(bus.records(0).len(), 2);
}

#[test]
fn bus_records_are_bounded() {
    let bus = PluginBus::new();
    for index in 0..(bus::MAX_BUS_RECORDS + 25) {
        bus.record_rejected("echo", "echo", format!("nope {index}"));
    }
    assert_eq!(bus.records(0).len(), bus::MAX_BUS_RECORDS);
    assert_eq!(bus.records(5).len(), 5);
}

#[test]
fn a_limited_bus_read_returns_the_newest_tail() {
    let bus = PluginBus::new();
    for index in 0..10 {
        bus.record_rejected("echo", "echo", format!("nope {index}"));
    }
    let all = bus.records(0);
    let tail = bus.records(3);
    assert_eq!(tail.len(), 3);
    assert_eq!(tail[0].seq, all[all.len() - 3].seq);
    assert_eq!(tail[2].seq, all[all.len() - 1].seq);
    assert!(tail[2].detail.ends_with("nope 9"));
}

/// The audit ring and the pending table used to share one lock, and a limited
/// read cloned the whole ring under it: the bus's own audit view held up every
/// request. A reader hammering `records` must not cost a single request.
#[test]
fn a_busy_audit_reader_does_not_block_requests() {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;

    let bus = Arc::new(PluginBus::new());
    let stop = Arc::new(AtomicBool::new(false));
    let reader = {
        let bus = bus.clone();
        let stop = stop.clone();
        std::thread::spawn(move || {
            while !stop.load(Ordering::Relaxed) {
                assert!(bus.records(24).len() <= 24);
            }
        })
    };
    for _ in 0..2_000 {
        let pending = bus.begin("echo", "echo#0", "echo", "echo").expect("slot");
        assert!(bus
            .complete(
                &pending.id,
                Reply {
                    ok: true,
                    result: json!("ok"),
                    error: None,
                },
            )
            .is_some());
    }
    stop.store(true, Ordering::Relaxed);
    reader.join().expect("the audit reader");
    assert_eq!(bus.pending_len(), 0);
}

/// A full table is backpressure, not a cliff: the caller waits for a slot and
/// is refused only when the backlog outlives its budget.
#[tokio::test]
async fn a_saturated_bus_waits_for_a_slot_before_refusing() {
    use std::sync::Arc;

    let bus = Arc::new(PluginBus::new());
    let mut held = Vec::new();
    while let Some(pending) = bus.begin("echo", "echo#0", "echo", "echo") {
        held.push(pending);
    }
    assert_eq!(held.len(), bus::MAX_PENDING_REQUESTS);

    let refused = bus
        .begin_awaiting("echo", "echo#0", "echo", "echo", Duration::from_millis(40))
        .await
        .expect_err("no slot and no patience");
    assert_eq!(refused.pending, bus::MAX_PENDING_REQUESTS);
    assert!(refused.message().contains("saturated"), "{}", refused.message());

    let waiter = {
        let bus = bus.clone();
        tokio::spawn(async move {
            bus.begin_awaiting("echo", "echo#0", "echo", "echo", Duration::from_secs(2))
                .await
        })
    };
    tokio::time::sleep(Duration::from_millis(40)).await;
    // Freeing one slot hands it to the waiter instead of refusing it.
    let freed = held.pop().expect("a held request");
    bus.expire(&freed.id);
    let pending = waiter
        .await
        .expect("the waiter task")
        .expect("the freed slot goes to the waiter");
    bus.expire(&pending.id);
    assert_eq!(bus.pending_len(), held.len());

    for pending in &held {
        bus.expire(&pending.id);
    }
    assert_eq!(bus.pending_len(), 0, "every path hands its slot back");
}

/// A request is a hashmap edit, a ring push and a oneshot send. The bound is
/// loose on purpose — what it catches is a lock held across per-message work.
#[test]
fn the_bus_sustains_a_burst_of_requests() {
    let bus = PluginBus::new();
    let started = std::time::Instant::now();
    for _ in 0..5_000 {
        let pending = bus.begin("echo", "echo#0", "echo", "echo").expect("slot");
        assert!(bus
            .complete(
                &pending.id,
                Reply {
                    ok: true,
                    result: json!("ok"),
                    error: None,
                },
            )
            .is_some());
    }
    assert_eq!(bus.pending_len(), 0);
    assert_eq!(bus.records(0).len(), bus::MAX_BUS_RECORDS);
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "5 000 bus round trips took {:?}",
        started.elapsed()
    );
}

// ─── Sink queues ─────────────────────────────────────────────────────────────

#[test]
fn instance_events_queue_and_drain() {
    let host = PluginHost::new(None);
    host.sink()
        .instance_event("echo", "echo#0", "echo/tick", json!({"n": 1}));
    host.sink()
        .instance_event("echo", "echo#1", "echo/tick", json!({"n": 2}));

    let peeked = host.sink().events("echo", false);
    assert_eq!(peeked.len(), 2);
    assert_eq!(peeked[1].instance, "echo#1");
    assert_eq!(
        host.sink().events("echo", false).len(),
        2,
        "peek keeps the queue"
    );

    let drained = host.sink().events("echo", true);
    assert_eq!(drained.len(), 2);
    assert!(host.sink().events("echo", false).is_empty());

    // The bus audit saw both events.
    assert!(host
        .bus()
        .records(0)
        .iter()
        .any(|record| record.kind == bus::BusKind::Event && record.topic == "echo/tick"));
}

/// A frame in the reserved `ipc/` namespace belongs to the bridge: it is
/// answered (or refused) there and never queued for the model, or `plugin`
/// action `events` would be flooded with bridge traffic.
#[test]
fn a_bridge_call_is_routed_and_never_queued_for_the_model() {
    let host = PluginHost::new(None);
    host.sink().instance_event(
        "clock",
        "clock#0",
        "ipc/call",
        json!({"id": "b1", "method": "ipc.status"}),
    );
    assert!(
        host.sink().events("clock", false).is_empty(),
        "bridge traffic must not reach the model"
    );
    // No policy is attached in this test (nothing was started), so the call is
    // refused — and the refusal is audited instead of silently dropped.
    let records = host.sink().bridge.records(0);
    assert_eq!(records.len(), 1);
    assert!(!records[0].ok);
    assert!(
        records[0].detail.contains("not attached"),
        "{}",
        records[0].detail
    );

    // The ordinary path is untouched: a normal topic still queues for the model.
    host.sink()
        .instance_event("clock", "clock#0", "clock/tick", json!({"n": 1}));
    assert_eq!(host.sink().events("clock", false).len(), 1);
}

#[test]
fn logs_are_ring_buffered() {
    let host = PluginHost::new(None);
    for index in 0..(MAX_LOG_ENTRIES + 5) {
        host.sink().log("echo", LOG_INFO, format!("line {index}"));
    }
    assert_eq!(host.logs("echo", 0).len(), MAX_LOG_ENTRIES);
    assert_eq!(host.logs("echo", 3).len(), 3);
    host.sink().clear_logs("echo");
    assert!(host.logs("echo", 0).is_empty());
}

#[test]
fn revision_tracks_registry_changes() {
    let host = PluginHost::new(None);
    let before = host.revision();
    assert_eq!(host.bump_revision(), before + 1);
}

// ─── End to end: a real child process ───────────────────────────────────────

const ECHO_SERVER: &str = r#"
const readline = require('node:readline');
const rl = readline.createInterface({ input: process.stdin });
const send = (value) => process.stdout.write(JSON.stringify(value) + '\n');
rl.on('line', (line) => {
  if (!line.trim()) return;
  let msg;
  try { msg = JSON.parse(line); } catch { return; }
  if (msg.type === 'hello') {
    send({ type: 'ready', plugin: msg.plugin, version: '1.0.0' });
    return;
  }
  if (msg.type === 'request') {
    const args = msg.args || {};
    if (msg.tool === 'echo') {
      send({ type: 'reply', id: msg.id, ok: true,
             result: { echo: args.message || '', instance: process.env.PLUGIN_INSTANCE } });
      return;
    }
    if (msg.tool === 'boom') {
      send({ type: 'reply', id: msg.id, ok: false, error: 'boom as requested' });
      return;
    }
    send({ type: 'reply', id: msg.id, ok: false, error: 'unknown tool ' + msg.tool });
    return;
  }
  if (msg.type === 'event') {
    send({ type: 'event', topic: 'echo/seen', payload: msg.payload });
    return;
  }
  if (msg.type === 'shutdown') process.exit(0);
});
"#;

fn write_echo_plugin(dir: &Path) -> Plugin {
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(dir.join("server.js"), ECHO_SERVER).unwrap();
    std::fs::write(dir.join("plugin.json"), "{}").unwrap();
    Plugin {
        workspace: dir.to_path_buf(),
        dir: dir.to_path_buf(),
        manifest: PluginManifest {
            id: "echo".to_string(),
            name: "Echo".to_string(),
            version: "1.0.0".to_string(),
            description: "test plugin".to_string(),
            runtime: PluginRuntime::Node,
            command: String::new(),
            args: vec![],
            entry: "server.js".to_string(),
            env: Default::default(),
            instances: 2,
            enabled: true,
            auto_start: true,
            call_timeout_ms: 5_000,
            tools: vec![PluginTool {
                name: "echo".to_string(),
                description: "Echo a message".to_string(),
                parameters: json!({
                    "type": "object",
                    "properties": { "message": { "type": "string" } }
                }),
                topic: "echo".to_string(),
            }],
            subscriptions: vec!["echo/#".to_string()],
            source: String::new(),
            ..Default::default()
        },
    }
}

#[tokio::test]
async fn a_real_plugin_answers_over_the_bus() {
    if crate::executable::resolve_executable("node").is_err() {
        eprintln!("skipping: node is not on PATH");
        return;
    }
    let root = std::env::temp_dir().join(format!("rabbit-plugin-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let plugin = write_echo_plugin(&root);

    let host = PluginHost::new(None);
    let reply = host
        .call(
            &plugin,
            "echo",
            "echo",
            json!({ "message": "hello bus" }),
            Duration::from_secs(10),
        )
        .await
        .expect("the echo tool answers");
    let parsed: Value = serde_json::from_str(&reply).expect("JSON result");
    assert_eq!(parsed["echo"], "hello bus");

    // Two instances, both ready: the request went to one of them.
    let live = host.status().await;
    assert_eq!(live.iter().filter(|view| view.state == "ready").count(), 2);

    // An error reply reaches the model as text, not as a failure of the call.
    let failure = host
        .call(&plugin, "boom", "echo", json!({}), Duration::from_secs(10))
        .await
        .expect("a plugin-level error still resolves the request");
    assert!(failure.contains("boom as requested"), "{failure}");

    // Fan-out: `echo/#` matches a publish to `echo/tick` for both instances.
    let mut registry = PluginRegistry::default();
    registry.plugins.push(plugin.clone());
    let recipients = host
        .publish(&registry, "echo/tick", json!({ "n": 1 }))
        .await
        .expect("both instances subscribe");
    assert_eq!(recipients.len(), 2);

    // … and the instance-pushed event was queued for the model.
    tokio::time::sleep(Duration::from_millis(150)).await;
    let events = host.sink().events("echo", false);
    assert!(!events.is_empty(), "instances pushed echo/seen events");
    assert_eq!(events[0].topic, "echo/seen");

    host.stop("echo").await;
    assert!(host.status().await.is_empty());
    let _ = std::fs::remove_dir_all(&root);
}

// ─── End to end: the backend → plugin event fan-out ─────────────────────────

const EVENT_SERVER: &str = r#"
const readline = require('node:readline');
const rl = readline.createInterface({ input: process.stdin });
const send = (value) => process.stdout.write(JSON.stringify(value) + '\n');
rl.on('line', (line) => {
  if (!line.trim()) return;
  let msg;
  try { msg = JSON.parse(line); } catch { return; }
  if (msg.type === 'hello') {
    send({ type: 'ready', plugin: msg.plugin, version: '1.0.0' });
    return;
  }
  if (msg.type === 'event') {
    // Report every frame the host pushed, so the log ring proves delivery.
    send({ type: 'log', level: 'info', message: 'frame ' + msg.topic });
    return;
  }
  if (msg.type === 'shutdown') process.exit(0);
});
"#;

fn write_event_plugin(dir: &Path) -> Plugin {
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(dir.join("server.js"), EVENT_SERVER).unwrap();
    std::fs::write(dir.join("plugin.json"), "{}").unwrap();
    Plugin {
        workspace: dir.to_path_buf(),
        dir: dir.to_path_buf(),
        manifest: PluginManifest {
            id: "events".to_string(),
            name: "Events".to_string(),
            version: "1.0.0".to_string(),
            description: "test plugin watching backend events".to_string(),
            runtime: PluginRuntime::Node,
            command: String::new(),
            args: vec![],
            entry: "server.js".to_string(),
            env: Default::default(),
            instances: 1,
            enabled: true,
            auto_start: true,
            call_timeout_ms: 5_000,
            tools: vec![],
            subscriptions: vec![],
            ipc: bridge::IpcPolicy {
                enabled: true,
                events: vec!["chat-*".to_string()],
                ..Default::default()
            },
            source: String::new(),
            ..Default::default()
        },
    }
}

/// What actually reached this plugin's stdin, as it reported back.
fn frames_seen(host: &PluginHost) -> usize {
    host.logs("events", 0)
        .iter()
        .filter(|entry| entry.message.contains("frame ipc/emit/chat-token"))
        .count()
}

async fn wait_for_frames(host: &PluginHost, expected: usize) -> usize {
    for _ in 0..80 {
        let seen = frames_seen(host);
        if seen >= expected {
            return seen;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    frames_seen(host)
}

#[tokio::test]
async fn an_event_reaches_a_plugin_across_a_restart() {
    if crate::executable::resolve_executable("node").is_err() {
        eprintln!("skipping: node is not on PATH");
        return;
    }
    let root = std::env::temp_dir().join(format!("rabbit-plugin-events-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let plugin = write_event_plugin(&root);

    let host = PluginHost::new(None);
    host.start(&plugin).await.expect("the event plugin starts");

    host.bridge()
        .publish("chat-token", &json!({ "turn_id": "t1", "delta": "hi" }));
    assert_eq!(
        wait_for_frames(&host, 1).await,
        1,
        "the first instance must receive the fanned-out event: {:?}",
        host.logs("events", 0)
    );

    // A restart reuses the label `events#0`. The queue belonged to the instance
    // that died; inheriting it swallows every later frame without a trace —
    // exactly why the WeChat bridge saw no `chat-token` after one restart.
    host.stop("events").await;
    host.start(&plugin).await.expect("the event plugin restarts");
    host.bridge()
        .publish("chat-token", &json!({ "turn_id": "t2", "delta": "again" }));
    assert_eq!(
        wait_for_frames(&host, 2).await,
        2,
        "a restarted instance must not inherit the dead queue: {:?}",
        host.logs("events", 0)
    );

    // Delivery keeps working frame after frame, not only for the first one.
    host.bridge()
        .publish("chat-token", &json!({ "turn_id": "t2", "delta": " more" }));
    assert_eq!(
        wait_for_frames(&host, 3).await,
        3,
        "delivery must keep working after the queue was rebuilt: {:?}",
        host.logs("events", 0)
    );

    // An event the manifest did not ask for is never delivered.
    host.bridge().publish("agent-task", &json!({ "id": "x" }));
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(
        frames_seen(&host),
        3,
        "ipc.events = [\"chat-*\"] must not deliver agent-task: {:?}",
        host.logs("events", 0)
    );

    host.stop("events").await;
    let _ = std::fs::remove_dir_all(&root);
}

/// The creation manual's settings example has to load: a doc that does not
/// parse is exactly how `missing field 'key'` reaches a user.
#[test]
fn the_creation_manual_settings_example_parses() {
    let manual = crate::prompt::plugin_manual();
    let example = manual
        .split("```yaml")
        .nth(1)
        .and_then(|rest| rest.split("```").next())
        .expect("the manual carries a yaml example");
    let schema: config::ConfigSchema =
        serde_yaml::from_str(example).unwrap_or_else(|err| panic!("manual example: {err}"));
    assert!(!schema.sections.is_empty());
    for section in &schema.sections {
        assert!(!section.key.is_empty(), "a section needs a key");
        assert!(!section.fields.is_empty(), "a section needs fields");
        for field in &section.fields {
            assert!(!field.key.is_empty(), "a field needs a key");
        }
    }
}

/// The manual is the only place a plugin author learns the bridge exists: if
/// the section leaves, `ipc/call` is undiscoverable and the bridge becomes dead
/// weight. Assert what a plugin actually types — and that the levels the manual
/// prints are still the levels the bridge enforces.
#[test]
fn the_creation_manual_documents_the_ipc_bridge() {
    let manual = crate::prompt::plugin_manual();
    for needle in [
        "## Calling the app: the IPC bridge",
        crate::plugins::bridge::TOPIC_CALL,
        crate::plugins::bridge::TOPIC_REPLY,
        "ipc.status",
        "session_busy",
        "\"ipc\": {",
    ] {
        assert!(
            manual.contains(needle),
            "the manual no longer carries {needle}"
        );
    }
    for (verb, level) in [
        ("chat.messages", crate::plugins::bridge::Level::Read),
        ("chat.new", crate::plugins::bridge::Level::Write),
        ("chat.append", crate::plugins::bridge::Level::Write),
        ("chat.send", crate::plugins::bridge::Level::Turn),
        ("chat.stop", crate::plugins::bridge::Level::Turn),
    ] {
        assert!(manual.contains(verb), "the manual no longer names {verb}");
        assert_eq!(
            crate::plugins::bridge::level_of(verb),
            Some(level),
            "{verb} changed level, but the manual's table still says {level:?}"
        );
    }
    assert_eq!(
        crate::plugins::bridge::level_of("ipc.status"),
        Some(crate::plugins::bridge::Level::Read)
    );

    // The block a plugin pastes into `plugin.json` has to load: a doc example
    // that does not parse is exactly how `unknown field` reaches a user.
    let start = manual.find("\"ipc\": {").expect("the manifest block");
    let rest = &manual[start + "\"ipc\":".len()..];
    let block = &rest[..rest.find("\n}").expect("the block closes") + 2];
    let policy: crate::plugins::bridge::IpcPolicy =
        serde_json::from_str(block).expect("the manual's ipc block parses");
    assert!(policy.enabled, "an example that is off teaches nothing");
    assert!(!policy.turns, "the example must not ask for turns");
    assert!(policy.allow.iter().any(|name| name == "ipc.status"));
}

/// The manual's `menus` example has to load: a doc example that does not parse
/// is how a plugin author ends up with a manifest the app rejects.
#[test]
fn the_creation_manual_menus_example_parses() {
    let manual = crate::prompt::plugin_manual();
    assert!(manual.contains("## Toolbar menus"), "the menus section left");
    let block = manual
        .split("```json")
        .skip(1)
        .filter_map(|rest| rest.split("```").next())
        .find(|block| block.contains("\"menus\""))
        .expect("the manual carries a menus example");
    let manifest: PluginManifest =
        serde_json::from_str(block).unwrap_or_else(|err| panic!("manual menus example: {err}"));
    let menus = manifest.toolbar_menus();
    assert_eq!(menus.len(), 2, "both example menus survive sanitising");
    assert!(menus.iter().any(|menu| menu
        .items
        .iter()
        .any(|item| matches!(item.action, PluginMenuAction::Url { .. }))));
    assert!(menus.iter().any(|menu| menu
        .items
        .iter()
        .any(|item| matches!(item.action, PluginMenuAction::File { .. }))));
    // The example's settings item is `page`, so the manifest has to declare
    // `config_page` for the sanitiser to keep it.
    assert!(menus.iter().any(|menu| menu
        .items
        .iter()
        .any(|item| matches!(item.action, PluginMenuAction::Page))));
}

/// The settings UI starts from `config_page`: the manual leads with the page
/// section, and the schema example stays inside the form section (the settings
/// example test reads the first `yaml` fence in the manual).
#[test]
fn the_creation_manual_leads_with_the_settings_page() {
    let manual = crate::prompt::plugin_manual();
    let page = manual
        .find("### Own page (`config_page`)")
        .expect("the manual carries the page section");
    let form = manual
        .find("### Generated form (`config.schema.yaml`)")
        .expect("the manual carries the form section");
    assert!(
        page < form,
        "config_page is the first choice, so its section comes first"
    );
    let example = manual.find("```yaml").expect("the schema example");
    assert!(
        form < example,
        "the yaml example belongs to the form section, not the page section"
    );
}

// ─── Host environment mount ──────────────────────────────────────────────────

/// A plugin child gets the same host mount `run_shell` gets: the app-data
/// directories first on `PATH`, and the venv named by `VIRTUAL_ENV` so an
/// activation inside the plugin is complete.
#[test]
fn plugin_children_mount_the_host_environment() {
    let venv = PathBuf::from("/tmp/env-root/py313");
    let dirs = vec![
        PathBuf::from("/tmp/env-root/bin"),
        crate::env::venv_bin_dir(&venv),
    ];
    let entries = instance::env_mounts(&dirs, Some(venv.as_path()));

    let paths: Vec<&(&'static str, std::ffi::OsString)> =
        entries.iter().filter(|(key, _)| *key == "PATH").collect();
    assert_eq!(paths.len(), 1, "PATH must be set once: {entries:?}");
    let parts: Vec<PathBuf> = std::env::split_paths(&paths[0].1).collect();
    assert_eq!(parts[0], dirs[0], "the env root comes first");
    assert_eq!(parts[1], dirs[1], "then the venv's bin directory");
    assert_eq!(
        parts.iter().filter(|part| **part == dirs[1]).count(),
        1,
        "the venv bin arrives both mounted and via `venv` — once on PATH: {parts:?}"
    );
    assert_eq!(
        entries
            .iter()
            .find(|(key, _)| *key == "VIRTUAL_ENV")
            .map(|(_, value)| value.clone()),
        Some(venv.into_os_string())
    );
}

/// No host environment — a sink without an app handle, or a host whose env is
/// not set up yet — leaves the child's environment alone.
#[test]
fn no_host_mount_adds_no_environment() {
    assert!(instance::env_mounts(&[], None).is_empty());

    let only_dirs = instance::env_mounts(&[PathBuf::from("/tmp/env-root/bin")], None);
    assert_eq!(only_dirs.len(), 1);
    assert_eq!(only_dirs[0].0, "PATH");
    assert!(
        only_dirs.iter().all(|(key, _)| *key != "VIRTUAL_ENV"),
        "no venv, no activation: {only_dirs:?}"
    );
}

/// A `python` runtime resolves from the mounted directory before the app's own
/// `PATH` — on a Windows host a bare `python` there is often a Store stub, and
/// passing an absolute launcher is what makes the plugin start at all.
#[test]
fn a_python_runtime_resolves_from_the_mount_first() {
    let dir = std::env::temp_dir().join(format!("ai-chat-plugin-interp-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let python = dir.join(if cfg!(windows) { "python.exe" } else { "python" });
    std::fs::write(&python, "").unwrap();

    let (program, flags) = PluginRuntime::Python
        .interpreter(std::slice::from_ref(&dir))
        .expect("the mounted interpreter is found");
    assert_eq!(PathBuf::from(&program), python);
    assert_eq!(flags, vec!["-u".to_string()]);
    let _ = std::fs::remove_dir_all(&dir);
}

// ─── Managed services: the app starts the process, the plugin dials in ──────

/// `managed` is only meaningful for a plugin that attaches to the bus: a
/// `spawn`/`both` plugin is already started by the app, and silently accepting
/// the combination would leave the manifest claiming two contradictory things.
#[test]
fn a_hosted_service_needs_a_service_transport() {
    let hosted: PluginManifest = serde_json::from_str(
        r#"{"name":"Clock","entry":"server.js","transport":"service","managed":true}"#,
    )
    .unwrap();
    assert!(hosted.hosts_process());
    assert!(!hosted.spawns_process(), "the app starts it, but not over stdio");
    assert!(hosted.validate().is_ok());

    // A service plugin without the flag keeps its own supervisor.
    let supervised: PluginManifest =
        serde_json::from_str(r#"{"name":"Clock","entry":"server.js","transport":"service"}"#)
            .unwrap();
    assert!(!supervised.hosts_process());
    assert!(supervised.validate().is_ok());

    for transport in ["spawn", "both"] {
        let contradictory: PluginManifest = serde_json::from_str(&format!(
            r#"{{"name":"Clock","entry":"server.js","transport":"{transport}","managed":true}}"#
        ))
        .unwrap();
        assert!(!contradictory.hosts_process());
        assert!(
            contradictory.validate().is_err(),
            "`managed` with transport `{transport}` must be rejected"
        );
    }
}

/// The endpoint reaches a child as environment entries — the port is bound
/// fresh on every launch and never written to disk, so this is the only way a
/// started service can learn where to dial.
#[test]
fn the_bus_endpoint_reaches_a_plugin_child_through_the_environment() {
    let endpoint = link::LinkEndpoint {
        protocol: link::LINK_PROTOCOL.to_string(),
        host: "127.0.0.1".to_string(),
        port: 55428,
        address: "127.0.0.1:55428".to_string(),
        token: "abc123".to_string(),
    };
    assert_eq!(
        instance::link_envs(Some(&endpoint)),
        vec![
            ("PLUGIN_LINK_ADDRESS", "127.0.0.1:55428".to_string()),
            ("PLUGIN_LINK_TOKEN", "abc123".to_string()),
        ]
    );
    // No endpoint bound: the variables are absent rather than empty, so a
    // plugin can tell "not offered" from "offered and blank".
    assert!(instance::link_envs(None).is_empty());
}

/// A plugin that never touches stdin: it dials `PLUGIN_LINK_ADDRESS`, presents
/// `PLUGIN_LINK_TOKEN` in its hello and serves requests over that socket.
const SERVICE_SERVER: &str = r#"
const net = require('node:net');
const address = process.env.PLUGIN_LINK_ADDRESS || '';
const token = process.env.PLUGIN_LINK_TOKEN || '';
const instance = process.env.PLUGIN_INSTANCE || '0';
const pluginId = process.env.PLUGIN_ID || 'svc';
const split = address.lastIndexOf(':');
if (split <= 0) { console.error('PLUGIN_LINK_ADDRESS is missing'); process.exit(2); }
const send = (socket, value) => socket.write(JSON.stringify(value) + '\n');
const socket = net.connect(
  { host: address.slice(0, split), port: Number(address.slice(split + 1)) },
  () => send(socket, { type: 'hello', plugin: pluginId, token, instance, version: '1.0.0' })
);
let buffer = '';
socket.on('data', (chunk) => {
  buffer += chunk.toString();
  let cut;
  while ((cut = buffer.indexOf('\n')) >= 0) {
    const line = buffer.slice(0, cut).trim();
    buffer = buffer.slice(cut + 1);
    if (!line) continue;
    let msg;
    try { msg = JSON.parse(line); } catch { continue; }
    if (msg.type === 'request') {
      send(socket, { type: 'reply', id: msg.id, ok: true,
                     result: { echo: (msg.args || {}).message || '', instance } });
    }
    if (msg.type === 'shutdown') { socket.destroy(); process.exit(0); }
  }
});
socket.on('error', (err) => { console.error('link error: ' + err.message); process.exit(3); });
socket.on('close', () => process.exit(0));
"#;

#[tokio::test]
async fn a_hosted_service_plugin_starts_attaches_and_stops() {
    if crate::executable::resolve_executable("node").is_err() {
        eprintln!("skipping: node is not on PATH");
        return;
    }
    let root = std::env::temp_dir().join(format!("rabbit-plugin-svc-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let dir = plugins_dir(&root).join("svc");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("server.js"), SERVICE_SERVER).unwrap();
    std::fs::write(
        dir.join("plugin.json"),
        r#"{"id":"svc","name":"Service","version":"1.0.0","entry":"server.js",
            "runtime":"node","transport":"service","managed":true,"instances":2,
            "tools":[{"name":"echo","description":"Echo a message",
                      "parameters":{"type":"object","properties":{"message":{"type":"string"}}}}]}"#,
    )
    .unwrap();

    let registry = load_plugins(&root);
    assert!(registry.issues.is_empty(), "{:?}", registry.issues);
    let plugin = registry.get("svc").expect("the manifest loads").clone();
    assert!(plugin.manifest.hosts_process());

    let host = PluginHost::new(None);
    let reply = host
        .call(
            &plugin,
            "echo",
            "svc",
            json!({ "message": "over the bus" }),
            Duration::from_secs(20),
        )
        .await
        .expect("the hosted service answers");
    let parsed: Value = serde_json::from_str(&reply).expect("JSON result");
    assert_eq!(parsed["echo"], "over the bus");

    // Both `instances` were started by the app and attached over the socket:
    // the pool holds `svc#link*` instances, the processes live beside it.
    assert_eq!(host.live_count("svc").await.unwrap(), 2);
    assert!(
        host.status().await.iter().all(|view| view.label.contains("#link")),
        "a hosted service is reached over the socket, not over stdio"
    );
    assert_eq!(
        host.managed_children.lock().await.get("svc").map(Vec::len),
        Some(2)
    );

    // Stopping ends the sockets *and* the processes behind them.
    host.stop("svc").await;
    assert!(host.status().await.is_empty());
    assert!(!host.managed_children.lock().await.contains_key("svc"));

    let _ = std::fs::remove_dir_all(&root);
}
