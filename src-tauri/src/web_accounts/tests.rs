//! Web accounts (S19, S29): validation, allowed domains, login URLs, status mapping.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};

use super::*;
use crate::browser::tests::{fake_config, testdata, Scratch};
use crate::browser::{BridgeConfig, BrowserBridge, LOGIN_OPEN_MESSAGE, PROFILE_LOCKED_MESSAGE};
use crate::storage::{open_memory, SettingsRepo, WebAccountsRepo};

const S5: &str = "Las compras, los pagos y las operaciones bancarias están bloqueados.";

struct Env {
    svc: Arc<WebAccounts>,
    settings: SettingsRepo,
    bridge: Arc<BrowserBridge>,
    edge_out: PathBuf,
    probe_log: PathBuf,
    argv_log: PathBuf,
    _dir: Scratch,
}

fn setup(extra: Vec<(&str, String)>) -> Env {
    setup_with(extra, |_| {})
}

fn setup_with(extra: Vec<(&str, String)>, tweak: impl FnOnce(&mut BridgeConfig)) -> Env {
    let dir = Scratch::new();
    let edge_out = dir.0.join("edge-args.txt");
    let probe_log = dir.0.join("probe.log");
    let argv_log = dir.0.join("argv.log");
    let mut c = fake_config(&dir.0);
    c.edge_path = Some(testdata("fake_edge.cmd"));
    c.env = vec![
        ("FAKE_EDGE_OUT".into(), edge_out.display().to_string()),
        ("FAKE_LOG".into(), probe_log.display().to_string()),
        ("FAKE_ARGV_LOG".into(), argv_log.display().to_string()),
    ];
    c.env
        .extend(extra.into_iter().map(|(k, v)| (k.to_string(), v)));
    tweak(&mut c);
    let bridge = BrowserBridge::new(c);
    let db = open_memory().unwrap();
    let settings = SettingsRepo::new(db.clone());
    let svc = WebAccounts::new(settings.clone(), WebAccountsRepo::new(db), bridge.clone());
    Env {
        svc,
        settings,
        bridge,
        edge_out,
        probe_log,
        argv_log,
        _dir: dir,
    }
}

fn add(name: &str, url: &str, read_only: bool) -> AddInput {
    AddInput {
        name: name.into(),
        url: url.into(),
        read_only,
    }
}

fn domains(e: &Env) -> Vec<(String, bool)> {
    e.settings
        .get()
        .allowed_domains
        .into_iter()
        .map(|d| (d.domain, d.read_only))
        .collect()
}

fn lines(p: &Path) -> Vec<String> {
    std::fs::read_to_string(p)
        .unwrap_or_default()
        .lines()
        .map(str::to_string)
        .collect()
}

async fn wait_lines(p: &Path, n: usize) -> Vec<String> {
    for _ in 0..60 {
        let l = lines(p);
        if l.len() >= n {
            return l;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    lines(p)
}

fn probes(e: &Env) -> Vec<Value> {
    lines(&e.probe_log)
        .iter()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .filter(|v| v["m"] == "session_probe")
        .collect()
}

// ---------------------------------------------------------------- list

#[test]
fn list_starts_with_the_four_services_each_with_its_own_url_and_domain() {
    let e = setup(vec![]);
    let v = e.svc.list().unwrap();
    let got: Vec<(&str, &str, &str, &str)> = v
        .iter()
        .map(|a| {
            (
                a.id.as_str(),
                a.name.as_str(),
                a.url.as_str(),
                a.domain.as_str(),
            )
        })
        .collect();
    assert_eq!(
        got,
        [
            (
                "gmail",
                "Gmail",
                "https://mail.google.com/",
                "mail.google.com"
            ),
            (
                "drive",
                "Google Drive",
                "https://drive.google.com/",
                "drive.google.com"
            ),
            ("asana", "Asana", "https://app.asana.com/", "app.asana.com"),
            (
                "whatsapp",
                "WhatsApp Web",
                "https://web.whatsapp.com/",
                "web.whatsapp.com"
            ),
        ]
    );
    assert!(v.iter().all(|a| a.builtin && !a.allowed));
    assert!(v
        .iter()
        .all(|a| a.status == "unverified" && a.checked_at.is_none()));
    assert!(
        v.iter()
            .find(|a| a.id == "whatsapp")
            .unwrap()
            .read_only_fixed
    );
    assert!(!v.iter().find(|a| a.id == "gmail").unwrap().read_only_fixed);
}

// ---------------------------------------------------------------- add: validation

#[test]
fn add_rejects_bad_input_with_exact_messages_and_stores_nothing() {
    let e = setup(vec![]);
    let cases: Vec<(AddInput, &str)> = vec![
        (
            add("  ", "https://a.example.com/", true),
            "El nombre debe tener entre 1 y 60 caracteres.",
        ),
        (
            add(&"x".repeat(61), "https://a.example.com/", true),
            "El nombre debe tener entre 1 y 60 caracteres.",
        ),
        (
            add("A", "http://a.example.com/", true),
            "La dirección debe empezar por https://.",
        ),
        (
            add("A", "ftp://a.example.com/", true),
            "La dirección debe empezar por https://.",
        ),
        (
            add("A", "javascript:alert(1)", true),
            "La dirección debe empezar por https://.",
        ),
        (
            add("A", "no es una url", true),
            "La dirección no es válida.",
        ),
        (
            add("A", "https://user:pw@a.example.com/", true),
            "La dirección no puede incluir usuario ni contraseña.",
        ),
        (
            add("A", "https://user@a.example.com/", true),
            "La dirección no puede incluir usuario ni contraseña.",
        ),
        (
            add("A", "https://localhost/", true),
            "La dirección debe tener un dominio válido (ej.: https://miempresa.com/).",
        ),
        (
            add(
                "A",
                &format!("https://a.example.com/{}", "x".repeat(2000)),
                true,
            ),
            "La dirección es demasiado larga (máximo 2000 caracteres).",
        ),
    ];
    for (input, msg) in cases {
        assert_eq!(e.svc.add(input).unwrap_err(), msg);
    }
    assert_eq!(e.svc.list().unwrap().len(), 4);
    assert!(domains(&e).is_empty());
}

#[test]
fn add_refuses_financial_and_user_blocked_sites_with_the_s5_message() {
    let e = setup(vec![]);
    e.settings
        .update(json!({"blockedDomains": ["tienda.example.com"], "allowedDomains": [{"domain": "keep.example.com", "readOnly": true}]}))
        .unwrap();
    for url in [
        "https://www.paypal.com/",
        "https://www.mibanco.com/",
        "https://shop.example.com/checkout/",
        "https://tienda.example.com/",
        "https://a.tienda.example.com/",
    ] {
        assert_eq!(
            e.svc.add(add("Sitio", url, false)).unwrap_err(),
            S5,
            "{url}"
        );
    }
    assert_eq!(e.svc.list().unwrap().len(), 4);
    assert_eq!(domains(&e), [("keep.example.com".to_string(), true)]);
}

#[test]
fn add_refuses_duplicate_names_and_hosts_including_the_built_in_services() {
    let e = setup(vec![]);
    e.svc
        .add(add("Mi CRM", "https://crm.example.com/inicio", true))
        .unwrap();
    assert_eq!(
        e.svc
            .add(add(" mi crm ", "https://otro.example.com/", true))
            .unwrap_err(),
        "Ya existe una cuenta con ese nombre."
    );
    assert_eq!(
        e.svc
            .add(add("Gmail", "https://otro.example.com/", true))
            .unwrap_err(),
        "Ya existe una cuenta con ese nombre."
    );
    assert_eq!(
        e.svc
            .add(add("Otro", "https://CRM.example.com/otra", true))
            .unwrap_err(),
        "Ya existe una cuenta para ese sitio (crm.example.com)."
    );
    assert_eq!(
        e.svc
            .add(add("Mi Asana", "https://app.asana.com/x", true))
            .unwrap_err(),
        "Ya existe una cuenta para ese sitio (app.asana.com)."
    );
    assert_eq!(e.svc.list().unwrap().len(), 5);
    assert_eq!(domains(&e).len(), 1);
}

// ---------------------------------------------------------------- add: allowed domains (L17)

#[test]
fn adding_a_site_stores_it_and_allows_its_host_with_the_chosen_level() {
    let e = setup(vec![]);
    let ro = e
        .svc
        .add(add(
            " Mi CRM ",
            "https://CRM.Example.com/inicio?x=1#f",
            true,
        ))
        .unwrap();
    assert_eq!(ro.name, "Mi CRM");
    assert_eq!(ro.kind, "custom");
    assert!(!ro.builtin);
    assert_eq!(ro.url, "https://crm.example.com/inicio?x=1");
    assert_eq!(ro.domain, "crm.example.com");
    assert!(ro.allowed);
    assert_eq!(ro.allowed_read_only, Some(true));
    let rw = e
        .svc
        .add(add("Wiki", "https://wiki.example.org/", false))
        .unwrap();
    assert_eq!(rw.allowed_read_only, Some(false));
    assert_eq!(
        domains(&e),
        [
            ("crm.example.com".to_string(), true),
            ("wiki.example.org".to_string(), false)
        ]
    );
    let all = e.svc.list().unwrap();
    assert_eq!(all.len(), 6);
    assert_eq!(all[4].name, "Mi CRM");
}

#[test]
fn adding_a_site_whose_host_is_already_allowed_sets_the_level_the_user_chose() {
    let e = setup(vec![]);
    e.settings
        .update(json!({"allowedDomains": [{"domain": "crm.example.com", "readOnly": true}]}))
        .unwrap();
    e.svc
        .add(add("CRM", "https://crm.example.com/", false))
        .unwrap();
    assert_eq!(domains(&e), [("crm.example.com".to_string(), false)]);
}

#[test]
fn if_the_domain_cannot_be_allowed_the_account_is_not_kept() {
    let e = setup(vec![]);
    let many: Vec<Value> = (0..200)
        .map(|i| json!({"domain": format!("d{i}.example.com"), "readOnly": true}))
        .collect();
    e.settings.update(json!({"allowedDomains": many})).unwrap();
    let err = e
        .svc
        .add(add("CRM", "https://crm.example.com/", false))
        .unwrap_err();
    assert_eq!(err, "Demasiados dominios permitidos (máximo 200).");
    assert_eq!(e.svc.list().unwrap().len(), 4);
    assert_eq!(domains(&e).len(), 200);
    // the name and host are free again
    e.settings.update(json!({"allowedDomains": []})).unwrap();
    e.svc
        .add(add("CRM", "https://crm.example.com/", false))
        .unwrap();
}

// ---------------------------------------------------------------- allow_domain

#[test]
fn allow_domain_adds_the_service_domain_and_whatsapp_is_always_read_only() {
    let e = setup(vec![]);
    let g = e.svc.allow_domain("gmail", false).unwrap();
    assert!(g.allowed);
    assert_eq!(g.allowed_read_only, Some(false));
    let d = e.svc.allow_domain("drive", true).unwrap();
    assert_eq!(d.allowed_read_only, Some(true));
    let w = e.svc.allow_domain("whatsapp", false).unwrap();
    assert_eq!(
        w.allowed_read_only,
        Some(true),
        "WhatsApp never gets write access"
    );
    assert_eq!(
        domains(&e),
        [
            ("mail.google.com".to_string(), false),
            ("drive.google.com".to_string(), true),
            ("web.whatsapp.com".to_string(), true),
        ]
    );
    // changing the level replaces the entry, no duplicate
    e.svc.allow_domain("gmail", true).unwrap();
    assert_eq!(domains(&e)[0], ("mail.google.com".to_string(), true));
    assert_eq!(domains(&e).len(), 3);
}

#[test]
fn allow_domain_rejects_unknown_and_malformed_ids() {
    let e = setup(vec![]);
    assert_eq!(
        e.svc.allow_domain("nope", true).unwrap_err(),
        "Identificador no válido."
    );
    assert_eq!(
        e.svc
            .allow_domain(&uuid::Uuid::new_v4().to_string(), true)
            .unwrap_err(),
        "Cuenta no encontrada."
    );
    assert!(domains(&e).is_empty());
}

// ---------------------------------------------------------------- remove

#[test]
fn remove_can_also_remove_the_domain_or_keep_it() {
    let e = setup(vec![]);
    let a = e
        .svc
        .add(add("CRM", "https://crm.example.com/", false))
        .unwrap();
    let b = e
        .svc
        .add(add("Wiki", "https://wiki.example.org/", true))
        .unwrap();
    e.svc.remove(&a.id, true).unwrap();
    assert_eq!(domains(&e), [("wiki.example.org".to_string(), true)]);
    e.svc.remove(&b.id, false).unwrap();
    assert_eq!(domains(&e), [("wiki.example.org".to_string(), true)]);
    assert_eq!(e.svc.list().unwrap().len(), 4);
    // the name and host can be used again
    e.svc
        .add(add("CRM", "https://crm.example.com/", true))
        .unwrap();
}

#[test]
fn remove_refuses_built_in_services_and_unknown_accounts() {
    let e = setup(vec![]);
    assert_eq!(
        e.svc.remove("gmail", true).unwrap_err(),
        "Los servicios integrados no se pueden quitar."
    );
    assert_eq!(
        e.svc
            .remove(&uuid::Uuid::new_v4().to_string(), true)
            .unwrap_err(),
        "Cuenta no encontrada."
    );
    assert_eq!(
        e.svc.remove("x", true).unwrap_err(),
        "Identificador no válido."
    );
}

#[test]
fn list_reflects_allowed_domains_set_elsewhere() {
    let e = setup(vec![]);
    e.settings
        .update(json!({"allowedDomains": [{"domain": "app.asana.com", "readOnly": true}]}))
        .unwrap();
    let a = e.svc.list().unwrap();
    let asana = a.iter().find(|x| x.id == "asana").unwrap();
    assert!(asana.allowed);
    assert_eq!(asana.allowed_read_only, Some(true));
    assert!(!a.iter().find(|x| x.id == "gmail").unwrap().allowed);
}

// ---------------------------------------------------------------- open login (S29 bug)

#[tokio::test(flavor = "multi_thread")]
async fn open_login_opens_edge_directly_at_the_service_url_without_automation() {
    let e = setup(vec![]);
    e.svc.open_login("gmail").await.unwrap();
    let l = wait_lines(&e.edge_out, 1).await;
    assert_eq!(l.len(), 1, "{l:?}");
    assert!(l[0].contains("--user-data-dir="), "{}", l[0]);
    assert!(l[0].contains("profile"), "{}", l[0]);
    assert!(
        l[0].trim_end().ends_with(" https://mail.google.com/"),
        "{}",
        l[0]
    );
    assert!(!l[0].contains("accounts.google.com"), "{}", l[0]);
    assert!(!l[0].contains("remote-debugging") && !l[0].contains("--enable-automation"));
    assert!(e.bridge.login_open());
    e.bridge.close_login();

    let c = e
        .svc
        .add(add("CRM", "https://crm.example.com/inicio", true))
        .unwrap();
    e.svc.open_login(&c.id).await.unwrap();
    let l = wait_lines(&e.edge_out, 2).await;
    assert!(
        l[1].trim_end().ends_with(" https://crm.example.com/inicio"),
        "{l:?}"
    );
    e.bridge.close_login();
}

#[tokio::test(flavor = "multi_thread")]
async fn open_login_for_another_service_while_the_window_is_open_goes_to_that_service() {
    let e = setup(vec![]);
    e.svc.open_login("drive").await.unwrap();
    e.svc.open_login("asana").await.unwrap();
    let l = wait_lines(&e.edge_out, 2).await;
    assert!(
        l[0].trim_end().ends_with(" https://drive.google.com/"),
        "{l:?}"
    );
    assert!(
        l[1].trim_end().ends_with(" https://app.asana.com/"),
        "{l:?}"
    );
    assert!(l[1].contains("--user-data-dir="));
    e.bridge.close_login();
}

#[tokio::test(flavor = "multi_thread")]
async fn open_login_refuses_unknown_accounts_and_sites_that_became_financial() {
    let e = setup(vec![]);
    assert_eq!(
        e.svc.open_login("zzz").await.unwrap_err(),
        "Identificador no válido."
    );
    let c = e
        .svc
        .add(add("Tienda", "https://tienda.example.com/", true))
        .unwrap();
    e.settings
        .update(json!({"blockedDomains": ["tienda.example.com"]}))
        .unwrap();
    assert_eq!(e.svc.open_login(&c.id).await.unwrap_err(), S5);
    assert!(!e.bridge.login_open());
    assert!(lines(&e.edge_out).is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn watch_login_reports_the_services_opened_once_the_window_is_closed() {
    let e = setup(vec![]);
    assert!(e.svc.watch_login().await.is_empty(), "nothing opened");
    e.svc.open_login("gmail").await.unwrap();
    e.svc.open_login("drive").await.unwrap();
    e.svc.open_login("gmail").await.unwrap();
    let bridge = e.bridge.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(400)).await;
        bridge.close_login();
    });
    let ids = e.svc.watch_login().await;
    assert_eq!(ids, ["gmail", "drive"]);
    assert!(
        e.svc.watch_login().await.is_empty(),
        "each opening is reported once"
    );
}

// ---------------------------------------------------------------- status mapping

#[test]
fn probe_results_map_to_statuses() {
    let m = |v: Value| status_from_probe(&v);
    assert_eq!(
        m(json!({"loggedIn": true, "reason": "x"})),
        ("connected", None)
    );
    assert_eq!(
        m(json!({"loggedIn": false, "reason": "x"})),
        ("no_session", None)
    );
    assert_eq!(
        m(json!({"loggedIn": null, "reason": "Hay una verificación (captcha) pendiente."})),
        (
            "error",
            Some("Hay una verificación (captcha) pendiente.".to_string())
        )
    );
    assert_eq!(
        m(json!({"loggedIn": "si"})),
        (
            "error",
            Some("Respuesta no válida del navegador.".to_string())
        )
    );
    assert_eq!(
        m(json!({})),
        (
            "error",
            Some("Respuesta no válida del navegador.".to_string())
        )
    );
    let long = m(json!({"loggedIn": null, "reason": "a".repeat(500)}));
    assert_eq!(long.1.unwrap().chars().count(), 160);
}

// ---------------------------------------------------------------- verify

#[tokio::test(flavor = "multi_thread")]
async fn verify_stores_connected_with_the_check_time_and_probes_the_start_url() {
    let e = setup(vec![(
        "FAKE_PROBE",
        r#"{"finalUrl":"https://mail.google.com/mail/u/0/","loggedIn":true,"reason":"Sesión activa."}"#.into(),
    )]);
    let v = e.svc.verify("gmail", false).await.unwrap();
    assert_eq!(v.status, "connected");
    assert!(v.detail.is_none());
    assert!(v.checked_at.as_deref().is_some_and(|t| t.contains('T')));
    let p = probes(&e);
    assert_eq!(p.len(), 1);
    assert_eq!(p[0]["p"]["url"], "https://mail.google.com/");
    assert_eq!(p[0]["p"]["kind"], "google");
    assert_eq!(e.svc.list().unwrap()[0].status, "connected");
    assert_eq!(
        e.bridge.pid().await,
        None,
        "the status check leaves no browser running"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn verify_maps_no_session_unknown_and_failed_checks() {
    let e = setup(vec![("FAKE_PROBE", r#"{"finalUrl":"https://app.asana.com/-/login","loggedIn":false,"reason":"Asana pide iniciar sesión."}"#.into())]);
    let v = e.svc.verify("asana", false).await.unwrap();
    assert_eq!((v.status.as_str(), v.detail), ("no_session", None));
    assert_eq!(probes(&e)[0]["p"]["kind"], "asana");

    let e = setup(vec![("FAKE_PROBE", r#"{"finalUrl":"https://web.whatsapp.com/","loggedIn":null,"reason":"WhatsApp Web no terminó de cargar; inténtalo de nuevo."}"#.into())]);
    let v = e.svc.verify("whatsapp", false).await.unwrap();
    assert_eq!(v.status, "error");
    assert_eq!(
        v.detail.as_deref(),
        Some("WhatsApp Web no terminó de cargar; inténtalo de nuevo.")
    );
    assert_eq!(probes(&e)[0]["p"]["kind"], "whatsapp");

    let e = setup(vec![("FAKE_PROBE_ERR", "navigation_failed".into())]);
    let c = e
        .svc
        .add(add("CRM", "https://crm.example.com/", true))
        .unwrap();
    let v = e.svc.verify(&c.id, false).await.unwrap();
    assert_eq!(v.status, "error");
    assert_eq!(v.detail.as_deref(), Some("No se pudo abrir la página."));
    assert_eq!(probes(&e)[0]["p"]["kind"], "custom");
    assert_eq!(probes(&e)[0]["p"]["url"], "https://crm.example.com/");
}

#[tokio::test(flavor = "multi_thread")]
async fn verify_refuses_while_the_login_window_is_open_or_a_task_is_running_and_keeps_the_old_status(
) {
    let e = setup(vec![]);
    e.svc.verify("drive", false).await.unwrap();
    assert_eq!(probes(&e).len(), 1);

    e.svc.open_login("drive").await.unwrap();
    assert_eq!(
        e.svc.verify("drive", false).await.unwrap_err(),
        LOGIN_OPEN_MESSAGE
    );
    e.bridge.close_login();

    assert_eq!(
        e.svc.verify("drive", true).await.unwrap_err(),
        "Hay una tarea en curso que puede estar usando el navegador. Espera a que termine o deténla para verificar."
    );
    assert_eq!(probes(&e).len(), 1, "no probe ran");
    assert_eq!(e.svc.list().unwrap()[1].status, "connected");
}

#[tokio::test(flavor = "multi_thread")]
async fn verify_rejects_bad_ids_and_sites_that_became_financial() {
    let e = setup(vec![]);
    assert_eq!(
        e.svc.verify("zzz", false).await.unwrap_err(),
        "Identificador no válido."
    );
    assert_eq!(
        e.svc
            .verify(&uuid::Uuid::new_v4().to_string(), false)
            .await
            .unwrap_err(),
        "Cuenta no encontrada."
    );
    let c = e
        .svc
        .add(add("Tienda", "https://tienda.example.com/", true))
        .unwrap();
    e.settings
        .update(json!({"blockedDomains": ["tienda.example.com"]}))
        .unwrap();
    assert_eq!(e.svc.verify(&c.id, false).await.unwrap_err(), S5);
    assert!(probes(&e).is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn removing_an_account_forgets_its_status() {
    let e = setup(vec![]);
    let c = e
        .svc
        .add(add("CRM", "https://crm.example.com/", true))
        .unwrap();
    e.svc.verify(&c.id, false).await.unwrap();
    e.svc.remove(&c.id, true).unwrap();
    let again = e
        .svc
        .add(add("CRM", "https://crm.example.com/", true))
        .unwrap();
    assert_eq!(again.status, "unverified");
    assert!(again.checked_at.is_none());
    let _ = &e.argv_log;
}

// ---------------------------------------------------------------- lingering Edge (S19, S29 bug)

#[tokio::test(flavor = "multi_thread")]
async fn closing_the_login_window_terminates_edge_and_reports_the_service_to_verify() {
    use std::sync::atomic::{AtomicBool, Ordering};
    let visible = Arc::new(AtomicBool::new(true));
    let v = visible.clone();
    let e = setup_with(vec![], move |c| {
        c.edge_image = "cmd.exe".into();
        c.login_gone_grace = Duration::from_millis(400);
        c.window_probe = Some(Arc::new(move |_| v.load(Ordering::SeqCst)));
    });
    e.svc.open_login("gmail").await.unwrap();
    let svc = e.svc.clone();
    let watcher = tokio::spawn(async move { svc.watch_login().await });
    tokio::time::sleep(Duration::from_millis(1200)).await;
    assert!(!watcher.is_finished(), "window still visible");
    visible.store(false, Ordering::SeqCst);
    let ids = tokio::time::timeout(Duration::from_secs(10), watcher)
        .await
        .expect("login-closed must fire once the window is gone")
        .unwrap();
    assert_eq!(ids, vec!["gmail".to_string()]);
    assert!(!e.bridge.login_open());
    assert!(e.bridge.profile_processes().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_locked_profile_shows_the_spanish_message_on_the_card_and_verify_works_again_after() {
    let e = setup(vec![("FAKE_LOCK_ALWAYS", "1".into())]);
    let v = e.svc.verify("gmail", false).await.unwrap();
    assert_eq!(v.status, "error");
    assert_eq!(
        v.detail.as_deref(),
        Some("El perfil de navegador de Farrx está en uso por otra ventana de Edge. Ciérrala y vuelve a intentarlo.")
    );
    assert_eq!(v.detail.as_deref(), Some(PROFILE_LOCKED_MESSAGE));
    // Retry ("Verificar" again) goes through the same path and is not blocked by the error.
    let v = e.svc.verify("gmail", false).await.unwrap();
    assert_eq!(v.status, "error");
    assert_eq!(v.detail.as_deref(), Some(PROFILE_LOCKED_MESSAGE));
}
