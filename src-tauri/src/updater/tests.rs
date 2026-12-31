use super::*;
use serde_json::json;

fn scratch() -> PathBuf {
    let d = std::env::temp_dir().join(format!("farrx-upd-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn placeholder_endpoint_or_empty_key_is_not_configured() {
    let ok = json!({"endpoints": ["https://github.com/acme/farrx/releases/latest/download/latest.json"], "pubkey": "abc"});
    assert_eq!(check_configuration(Some(&ok)), Ok(()));
    let placeholder = json!({"endpoints": ["https://github.com/OWNER/REPO/releases/latest/download/latest.json"], "pubkey": "abc"});
    assert_eq!(
        check_configuration(Some(&placeholder)).unwrap_err(),
        NOT_CONFIGURED
    );
    let no_key = json!({"endpoints": ["https://github.com/acme/farrx/x.json"], "pubkey": "  "});
    assert!(check_configuration(Some(&no_key)).is_err());
    let no_endpoints = json!({"endpoints": [], "pubkey": "abc"});
    assert!(check_configuration(Some(&no_endpoints)).is_err());
    assert!(check_configuration(None).is_err());
}

#[test]
fn the_committed_config_is_unconfigured_until_the_owner_fills_it_in() {
    // Guards the TODO: the shipped placeholder must keep the app from calling GitHub blindly.
    let conf: Value = serde_json::from_str(
        &std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/tauri.conf.json")).unwrap(),
    )
    .unwrap();
    let updater = conf.pointer("/plugins/updater").expect("plugins.updater");
    assert!(updater["endpoints"][0]
        .as_str()
        .unwrap()
        .contains(ENDPOINT_PLACEHOLDER));
    assert!(check_configuration(Some(updater)).is_err());
}

#[test]
fn install_only_the_version_the_user_accepted() {
    assert_eq!(ensure_consented(Some("0.2.0"), "0.2.0"), Ok(()));
    let e = ensure_consented(Some("0.3.0"), "0.2.0").unwrap_err();
    assert!(e.contains("0.3.0") && e.contains("0.2.0"), "{e}");
    assert!(ensure_consented(None, "0.2.0")
        .unwrap_err()
        .contains("Busca actualizaciones"));
}

#[test]
fn errors_are_spanish_and_do_not_leak_internals() {
    use tauri_plugin_updater::Error as E;
    assert!(friendly_error(&E::ReleaseNotFound).starts_with("Todavía no hay versiones"));
    assert_eq!(friendly_error(&E::EmptyEndpoints), NOT_CONFIGURED);
    let net = friendly_error(&E::Network("tcp connect error 10.0.0.1".into()));
    assert!(!net.contains("10.0.0.1"), "{net}");
    assert!(friendly_error(&E::SignatureUtf8("x".into())).contains("firma"));
}

#[test]
fn auto_check_defaults_on_and_persists() {
    let dir = scratch();
    let file = dir.join("updates.json");
    assert!(load_auto_check(&file));
    save_auto_check(&file, false).unwrap();
    assert!(!load_auto_check(&file));
    save_auto_check(&file, true).unwrap();
    assert!(load_auto_check(&file));
    std::fs::write(&file, "no es json").unwrap();
    assert!(load_auto_check(&file));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn info_serializes_for_the_ui() {
    let v = serde_json::to_value(UpdateInfo::none()).unwrap();
    assert_eq!(
        v,
        json!({"available": false, "version": null, "notes": null, "date": null})
    );
}
