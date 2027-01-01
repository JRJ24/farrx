//! Bridge tests against `testdata/fake_sidecar.cjs` (a scripted stand-in for the real sidecar).

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::json;
use tokio_util::sync::CancellationToken;

use super::*;

pub(crate) fn testdata(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("src")
        .join("browser")
        .join("testdata")
        .join(name)
}

/// Scratch directory under the system temp dir, removed on drop.
pub(crate) struct Scratch(pub PathBuf);

impl Scratch {
    pub fn new() -> Self {
        let p = std::env::temp_dir().join(format!("farrx-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&p).unwrap();
        Self(p)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub(crate) fn fake_config(dir: &Path) -> BridgeConfig {
    let mut c = BridgeConfig::new(dir.join("profile"), dir.join("downloads"));
    c.sidecar = Some(testdata("fake_sidecar.cjs"));
    c.node = Some(std::env::var("FARRX_NODE").unwrap_or_else(|_| "node".into()));
    c
}

pub(crate) fn alive(pid: u32) -> bool {
    let out = std::process::Command::new("tasklist")
        .args(["/FI", &format!("PID eq {pid}"), "/NH"])
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).contains(&pid.to_string())
}

async fn gone(pid: u32) -> bool {
    for _ in 0..40 {
        if !alive(pid) {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    false
}

fn tok() -> CancellationToken {
    CancellationToken::new()
}

#[tokio::test(flavor = "multi_thread")]
async fn spawns_lazily_waits_for_ready_and_answers() {
    let dir = Scratch::new();
    let b = BrowserBridge::new(fake_config(&dir.0));
    assert_eq!(b.pid().await, None, "nothing runs before the first use");
    let r = b.call("ping", json!({}), &tok()).await.unwrap();
    assert_eq!(r["version"], 1);
    assert!(b.pid().await.is_some());
    b.close().await;
    assert_eq!(b.pid().await, None);
}

#[tokio::test(flavor = "multi_thread")]
async fn ready_timeout_is_reported_and_leaves_nothing_running() {
    let dir = Scratch::new();
    let mut c = fake_config(&dir.0);
    c.env = vec![("FAKE_READY_DELAY".into(), "5000".into())];
    c.ready_timeout = Duration::from_millis(400);
    let b = BrowserBridge::new(c);
    let e = b.call("ping", json!({}), &tok()).await.unwrap_err();
    assert!(matches!(e, BrowserError::Timeout(_)), "{e:?}");
    assert_eq!(b.pid().await, None);
}

#[tokio::test(flavor = "multi_thread")]
async fn missing_sidecar_and_missing_node_have_clear_spanish_errors() {
    let dir = Scratch::new();
    let mut c = fake_config(&dir.0);
    c.sidecar = Some(dir.0.join("no-existe.js"));
    let e = BrowserBridge::new(c)
        .call("ping", json!({}), &tok())
        .await
        .unwrap_err();
    assert_eq!(e, BrowserError::MissingSidecar);
    assert_eq!(
        e.to_string(),
        "Falta compilar el navegador: npm --prefix sidecar run build"
    );

    let mut c = fake_config(&dir.0);
    c.node = Some("farrx-node-que-no-existe".into());
    let e = BrowserBridge::new(c)
        .call("ping", json!({}), &tok())
        .await
        .unwrap_err();
    assert!(e.to_string().contains("Node.js"), "{e}");
}

#[test]
fn sidecar_is_resolved_from_resources_when_present() {
    let dir = Scratch::new();
    let dist = dir.0.join("res").join("sidecar").join("dist");
    std::fs::create_dir_all(&dist).unwrap();
    std::fs::write(dist.join("index.js"), "").unwrap();
    let mut c = fake_config(&dir.0);
    c.sidecar = None;
    c.resource_dir = Some(dir.0.join("res"));
    let b = BrowserBridge::new(c);
    // The bundled sidecar wins even over FARRX_SIDECAR.
    assert_eq!(b.resolve_sidecar().unwrap(), dist.join("index.js"));
}

#[test]
fn sidecar_order_is_resources_then_env_then_repo() {
    let dir = Scratch::new();
    let res = dir.0.join("res");
    let repo = PathBuf::from("repo/index.js");
    assert_eq!(pick_sidecar(None, Some(&res), repo.clone()), repo);
    assert_eq!(
        pick_sidecar(Some("X:\\s.js".into()), Some(&res), repo.clone()),
        PathBuf::from("X:\\s.js")
    );
    assert_eq!(pick_sidecar(Some(" ".into()), None, repo.clone()), repo);
    let dist = res.join("sidecar").join("dist");
    std::fs::create_dir_all(&dist).unwrap();
    std::fs::write(dist.join("index.js"), "").unwrap();
    assert_eq!(
        pick_sidecar(Some("X:\\s.js".into()), Some(&res), repo),
        dist.join("index.js")
    );
}

#[test]
fn node_is_bundled_first_and_production_never_uses_path() {
    let dir = Scratch::new();
    let res = dir.0.join("res");
    // Production without a bundled node and without FARRX_NODE: an error, never `node`.
    let e = resolve_node(None, None, Some(&res), true).unwrap_err();
    assert!(e.contains("Reinstala Farrx"), "{e}");
    assert!(resolve_node(None, None, None, true).is_err());
    assert!(resolve_node(None, Some("  ".into()), Some(&res), true).is_err());
    // FARRX_NODE is accepted in production.
    assert_eq!(
        resolve_node(None, Some("C:\\n\\node.exe".into()), Some(&res), true).unwrap(),
        "C:\\n\\node.exe"
    );
    // Dev may use PATH.
    assert_eq!(resolve_node(None, None, Some(&res), false).unwrap(), "node");
    // The bundled node wins over FARRX_NODE, in production and in dev.
    let bundled = res.join("node");
    std::fs::create_dir_all(&bundled).unwrap();
    std::fs::write(bundled.join("node.exe"), "").unwrap();
    let want = bundled.join("node.exe").to_string_lossy().into_owned();
    for production in [true, false] {
        assert_eq!(
            resolve_node(None, Some("X:\\n.exe".into()), Some(&res), production).unwrap(),
            want
        );
    }
    // The explicit test override still comes first.
    assert_eq!(
        resolve_node(Some("fake".into()), None, Some(&res), true).unwrap(),
        "fake"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn error_replies_map_to_remote_errors_and_keep_the_session() {
    let dir = Scratch::new();
    let b = BrowserBridge::new(fake_config(&dir.0));
    b.call("open", json!({"url": "https://app.asana.com/home"}), &tok())
        .await
        .unwrap();
    let pid = b.pid().await;
    let e = b
        .call("describe", json!({"ref": "zz"}), &tok())
        .await
        .unwrap_err();
    assert_eq!(
        e,
        BrowserError::Remote {
            code: "not_found".into(),
            message: "Elemento no encontrado.".into()
        }
    );
    assert!(e.to_string().contains("web_read"), "{e}");
    assert_eq!(b.pid().await, pid, "a remote error does not restart");
    let p = page_of(&b.call("snapshot", json!({}), &tok()).await.unwrap()).unwrap();
    assert_eq!(p.url, "https://app.asana.com/home");
    assert_eq!(p.challenge, None);
}

#[tokio::test(flavor = "multi_thread")]
async fn request_timeout_kills_and_the_next_call_restarts() {
    let dir = Scratch::new();
    let b = BrowserBridge::new(fake_config(&dir.0));
    let e = b
        .call_with("__hang", json!({}), &tok(), Duration::from_millis(300))
        .await
        .unwrap_err();
    assert!(matches!(e, BrowserError::Timeout(_)), "{e:?}");
    assert_eq!(b.pid().await, None);
    b.call("ping", json!({}), &tok()).await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn oversized_and_garbage_lines_are_protocol_errors() {
    let dir = Scratch::new();
    let b = BrowserBridge::new(fake_config(&dir.0));
    let e = b.call("__big", json!({}), &tok()).await.unwrap_err();
    assert!(matches!(e, BrowserError::Protocol(_)), "{e:?}");
    let e = b.call("__garbage", json!({}), &tok()).await.unwrap_err();
    assert!(matches!(e, BrowserError::Protocol(_)), "{e:?}");
    b.call("ping", json!({}), &tok()).await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn restarts_transparently_after_a_crash() {
    let dir = Scratch::new();
    let b = BrowserBridge::new(fake_config(&dir.0));
    b.call("ping", json!({}), &tok()).await.unwrap();
    let first = b.pid().await.unwrap();
    let e = b.call("__crash", json!({}), &tok()).await.unwrap_err();
    assert_eq!(e, BrowserError::Closed);
    b.call("ping", json!({}), &tok()).await.unwrap();
    let second = b.pid().await.unwrap();
    assert_ne!(first, second);
}

#[tokio::test(flavor = "multi_thread")]
async fn closes_after_idle_and_reopens_on_demand() {
    let dir = Scratch::new();
    let mut c = fake_config(&dir.0);
    c.idle_timeout = Duration::from_millis(250);
    let b = BrowserBridge::new(c);
    b.call("ping", json!({}), &tok()).await.unwrap();
    let pid = b.pid().await.unwrap();
    tokio::time::sleep(Duration::from_millis(1200)).await;
    assert_eq!(b.pid().await, None, "idle sidecar must be closed");
    assert!(gone(pid).await);
    b.call("ping", json!({}), &tok()).await.unwrap();
    assert!(b.pid().await.is_some());
}

#[tokio::test(flavor = "multi_thread")]
async fn cancellation_kills_the_whole_tree_quickly() {
    let dir = Scratch::new();
    let b = BrowserBridge::new(fake_config(&dir.0));
    let r = b.call("__spawn_child", json!({}), &tok()).await.unwrap();
    let child = r["pid"].as_u64().unwrap() as u32;
    let sidecar = b.pid().await.unwrap();
    assert!(alive(child) && alive(sidecar));

    let cancel = tok();
    let c2 = cancel.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(200)).await;
        c2.cancel();
    });
    let start = Instant::now();
    let e = b.call("__hang", json!({}), &cancel).await.unwrap_err();
    assert_eq!(e, BrowserError::Cancelled);
    assert!(
        start.elapsed() < Duration::from_secs(2),
        "{:?}",
        start.elapsed()
    );
    assert!(gone(sidecar).await, "sidecar still running");
    assert!(gone(child).await, "grandchild still running");
}

#[tokio::test(flavor = "multi_thread")]
async fn kill_from_the_stop_button_interrupts_a_running_call() {
    let dir = Scratch::new();
    let b = BrowserBridge::new(fake_config(&dir.0));
    b.call("ping", json!({}), &tok()).await.unwrap();
    let sidecar = b.pid().await.unwrap();
    let b2 = b.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(200)).await;
        b2.kill();
    });
    let start = Instant::now();
    let e = b.call("__hang", json!({}), &tok()).await.unwrap_err();
    assert!(
        matches!(e, BrowserError::Closed | BrowserError::Cancelled),
        "{e:?}"
    );
    assert!(start.elapsed() < Duration::from_secs(2));
    assert!(gone(sidecar).await);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_cancelled_token_never_starts_the_browser() {
    let dir = Scratch::new();
    let b = BrowserBridge::new(fake_config(&dir.0));
    let c = tok();
    c.cancel();
    let e = b.call("ping", json!({}), &c).await.unwrap_err();
    assert_eq!(e, BrowserError::Cancelled);
    assert_eq!(b.pid().await, None);
}

#[tokio::test(flavor = "multi_thread")]
async fn login_window_closes_the_sidecar_blocks_calls_and_has_no_automation_flags() {
    let dir = Scratch::new();
    let out = dir.0.join("edge-args.txt");
    let mut c = fake_config(&dir.0);
    c.edge_path = Some(testdata("fake_edge.cmd"));
    c.env = vec![("FAKE_EDGE_OUT".into(), out.display().to_string())];
    let b = BrowserBridge::new(c);
    b.call("ping", json!({}), &tok()).await.unwrap();
    let sidecar = b.pid().await.unwrap();

    assert!(b
        .open_login(Some("javascript:alert(1)".into()))
        .await
        .is_err());
    assert!(!b.login_open());

    b.open_login(None).await.unwrap();
    assert!(b.login_open());
    assert_eq!(b.pid().await, None, "the sidecar must be closed first");
    assert!(gone(sidecar).await);
    let e = b.call("ping", json!({}), &tok()).await.unwrap_err();
    assert_eq!(e, BrowserError::LoginOpen);
    assert_eq!(
        e.to_string(),
        "Cierra la ventana de inicio de sesión del navegador para continuar."
    );
    for _ in 0..40 {
        if out.exists() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let args = std::fs::read_to_string(&out).unwrap();
    assert!(args.contains("--user-data-dir="), "{args}");
    assert!(
        args.contains("browser-profile") || args.contains("profile"),
        "{args}"
    );
    assert!(args.contains("https://accounts.google.com"), "{args}");
    assert!(!args.contains("remote-debugging") && !args.contains("--enable-automation"));

    // The user closes the window: tools work again.
    b.close_login();
    assert!(!b.login_open());
    b.call("ping", json!({}), &tok()).await.unwrap();
}

// ---------------------------------------------------------------- session probe (S29)

fn argv_of(p: &Path) -> Vec<Vec<String>> {
    std::fs::read_to_string(p)
        .unwrap_or_default()
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect()
}

fn probe_config(dir: &Path) -> (BridgeConfig, PathBuf) {
    let argv = dir.join("argv.log");
    let mut c = fake_config(dir);
    c.env = vec![("FAKE_ARGV_LOG".into(), argv.display().to_string())];
    (c, argv)
}

#[tokio::test(flavor = "multi_thread")]
async fn probe_runs_headless_and_leaves_no_browser_running() {
    let dir = Scratch::new();
    let (c, argv) = probe_config(&dir.0);
    let b = BrowserBridge::new(c);
    let v = b
        .probe_session("https://mail.google.com/", "google")
        .await
        .unwrap();
    assert_eq!(v["loggedIn"], true);
    let a = argv_of(&argv);
    assert_eq!(a.len(), 1);
    assert!(a[0].contains(&"--headless".to_string()), "{a:?}");
    assert!(!a[0].contains(&"--offscreen".to_string()), "{a:?}");
    assert!(
        a[0].iter().any(|x| x.contains("profile")),
        "same dedicated profile: {a:?}"
    );
    assert_eq!(b.pid().await, None);
}

#[tokio::test(flavor = "multi_thread")]
async fn probe_for_whatsapp_runs_headed_but_off_screen() {
    let dir = Scratch::new();
    let (c, argv) = probe_config(&dir.0);
    let b = BrowserBridge::new(c);
    b.probe_session("https://web.whatsapp.com/", "whatsapp")
        .await
        .unwrap();
    let a = argv_of(&argv);
    assert!(a[0].contains(&"--offscreen".to_string()), "{a:?}");
    assert!(!a[0].contains(&"--headless".to_string()), "{a:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn probe_replaces_an_idle_browser_and_a_later_call_starts_a_normal_one() {
    let dir = Scratch::new();
    let (c, argv) = probe_config(&dir.0);
    let b = BrowserBridge::new(c);
    b.call("ping", json!({}), &tok()).await.unwrap();
    let idle = b.pid().await.unwrap();
    b.probe_session("https://app.asana.com/", "asana")
        .await
        .unwrap();
    assert!(
        gone(idle).await,
        "the idle browser holds the profile: it must be closed first"
    );
    assert_eq!(b.pid().await, None);
    b.call("ping", json!({}), &tok()).await.unwrap();
    let a = argv_of(&argv);
    assert_eq!(a.len(), 3);
    assert!(
        !a[2].contains(&"--headless".to_string()),
        "normal tasks keep the visible browser: {a:?}"
    );
    b.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn probe_refuses_while_the_login_window_is_open_or_the_browser_is_busy() {
    let dir = Scratch::new();
    let mut c = fake_config(&dir.0);
    c.edge_path = Some(testdata("fake_edge.cmd"));
    let b = BrowserBridge::new(c);
    b.open_login(None).await.unwrap();
    assert_eq!(
        b.probe_session("https://app.asana.com/", "asana")
            .await
            .unwrap_err(),
        BrowserError::LoginOpen
    );
    b.close_login();

    let token = tok();
    let busy = {
        let b = b.clone();
        let t = token.clone();
        tokio::spawn(async move { b.call("__hang", json!({}), &t).await })
    };
    tokio::time::sleep(Duration::from_millis(600)).await;
    let e = b
        .probe_session("https://app.asana.com/", "asana")
        .await
        .unwrap_err();
    assert_eq!(e, BrowserError::InUse);
    assert_eq!(
        e.to_string(),
        "El navegador está en uso por una tarea. Espera a que termine."
    );
    token.cancel();
    let _ = busy.await;
}

#[tokio::test(flavor = "multi_thread")]
async fn probe_reports_sidecar_errors() {
    let dir = Scratch::new();
    let mut c = fake_config(&dir.0);
    c.env = vec![("FAKE_PROBE_ERR".into(), "forbidden".into())];
    let b = BrowserBridge::new(c);
    let e = b
        .probe_session("https://app.asana.com/", "asana")
        .await
        .unwrap_err();
    assert!(matches!(e, BrowserError::Remote { .. }), "{e:?}");
    assert_eq!(b.pid().await, None);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_second_open_login_while_the_window_is_open_forwards_the_new_url() {
    let dir = Scratch::new();
    let out = dir.0.join("edge-args.txt");
    let mut c = fake_config(&dir.0);
    c.edge_path = Some(testdata("fake_edge.cmd"));
    c.env = vec![("FAKE_EDGE_OUT".into(), out.display().to_string())];
    let b = BrowserBridge::new(c);
    b.open_login(Some("https://mail.google.com/".into()))
        .await
        .unwrap();
    b.open_login(Some("https://app.asana.com/".into()))
        .await
        .unwrap();
    for _ in 0..60 {
        if std::fs::read_to_string(&out)
            .map(|s| s.lines().count())
            .unwrap_or(0)
            >= 2
        {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let s = std::fs::read_to_string(&out).unwrap();
    assert!(
        s.contains("https://mail.google.com/") && s.contains("https://app.asana.com/"),
        "{s}"
    );
    assert!(b.login_open());
    b.close_login();
}
