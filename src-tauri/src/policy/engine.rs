use url::Url;

use super::paths::{is_path_allowed, normalize_windows_path};
use super::purchase::{is_financial_url_with, is_purchase_text, text_has_financial_url};
use super::types::{Decision, Target, ToolCategory};
use crate::types::{AllowedDomain, ModifyMode, RiskLevel, Settings};

pub struct PolicyRequest<'a> {
    pub tool: &'a str,
    pub level: RiskLevel,
    pub category: ToolCategory,
    pub targets: &'a [Target],
    /// True once the task has read external content (web, mail, files).
    pub tainted: bool,
    pub settings: &'a Settings,
    /// Exact human readable action, used by the purchase guard for web actions.
    pub action_text: Option<&'a str>,
}

const PURCHASE_DENIAL: &str =
    "Las compras, los pagos y las operaciones bancarias están bloqueados.";

fn deny(reason: impl Into<String>) -> Decision {
    Decision::Deny {
        reason: reason.into(),
    }
}

/// The single authority on whether a tool call may run (S4-S7).
/// It is pure: same input, same decision. The model never sees or bypasses it.
pub fn evaluate_policy(req: &PolicyRequest<'_>) -> Decision {
    if req.level == RiskLevel::Blocked {
        return deny("Esta acción está bloqueada por seguridad.");
    }

    // S5: purchases/payments/banking — before the allowlist so allowlisting cannot unlock them.
    for t in req.targets {
        if let Target::Url(u) = t {
            if is_financial_url_with(u, &req.settings.blocked_domains) {
                return deny(PURCHASE_DENIAL);
            }
        }
    }
    if matches!(req.category, ToolCategory::Web | ToolCategory::Connector) {
        if let Some(text) = req.action_text {
            if is_purchase_text(text) || text_has_financial_url(text, &req.settings.blocked_domains)
            {
                return deny(PURCHASE_DENIAL);
            }
        }
    }

    // S7: every target must be on the allowlist.
    for t in req.targets {
        if let Some(reason) = check_target(t, req.level, req.settings) {
            return deny(reason);
        }
    }

    // S4: risk levels.
    match req.level {
        RiskLevel::Read => Decision::Allow,
        RiskLevel::Modify => {
            if req.settings.modify_mode == ModifyMode::Auto && !req.tainted {
                Decision::Allow
            } else {
                let reason = if req.tainted && req.settings.modify_mode == ModifyMode::Auto {
                    "La tarea leyó contenido externo: confirma esta modificación."
                } else {
                    "Modificar requiere tu confirmación (según tu configuración)."
                };
                Decision::Confirm {
                    reason: reason.into(),
                }
            }
        }
        RiskLevel::Dangerous => Decision::Confirm {
            reason: "Esta acción siempre requiere tu confirmación.".into(),
        },
        RiskLevel::Blocked => deny("Esta acción está bloqueada por seguridad."),
    }
}

fn check_target(target: &Target, level: RiskLevel, settings: &Settings) -> Option<String> {
    match target {
        Target::Path(p) => {
            if normalize_windows_path(p).is_none() {
                return Some(format!("Ruta no válida: \"{p}\"."));
            }
            if is_path_allowed(p, &settings.allowed_folders) {
                None
            } else {
                Some(format!(
                    "La carpeta de \"{p}\" no está en tu lista permitida."
                ))
            }
        }
        Target::App(name) => {
            let wanted = name.trim().to_lowercase();
            if settings
                .allowed_apps
                .iter()
                .any(|a| a.trim().to_lowercase() == wanted)
            {
                None
            } else {
                Some(format!(
                    "La aplicación \"{name}\" no está en tu lista permitida."
                ))
            }
        }
        Target::Url(u) => match match_domain(u, &settings.allowed_domains) {
            DomainMatch::Invalid => Some(format!("Dirección no válida o no permitida: \"{u}\".")),
            DomainMatch::None => Some(format!(
                "El dominio de \"{u}\" no está en tu lista permitida."
            )),
            DomainMatch::Found(d) if d.read_only && level != RiskLevel::Read => Some(format!(
                "\"{}\" está configurado como solo lectura.",
                d.domain
            )),
            DomainMatch::Found(_) => None,
        },
    }
}

enum DomainMatch<'a> {
    Invalid,
    None,
    Found(&'a AllowedDomain),
}

fn match_domain<'a>(raw_url: &str, allowed: &'a [AllowedDomain]) -> DomainMatch<'a> {
    let Ok(parsed) = Url::parse(raw_url) else {
        return DomainMatch::Invalid;
    };
    if parsed.scheme() != "https" && parsed.scheme() != "http" {
        return DomainMatch::Invalid;
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return DomainMatch::Invalid;
    }
    let Some(host) = parsed.host_str() else {
        return DomainMatch::Invalid;
    };
    let host = host.to_lowercase();
    let host = host.strip_suffix('.').unwrap_or(&host);
    // Most specific match wins (e.g. a read-only subdomain inside a writable parent).
    let mut best: Option<&AllowedDomain> = None;
    for d in allowed {
        let dom = d.domain.to_lowercase();
        if (host == dom || host.ends_with(&format!(".{dom}")))
            && best.is_none_or(|b| dom.len() > b.domain.len())
        {
            best = Some(d);
        }
    }
    best.map_or(DomainMatch::None, DomainMatch::Found)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::settings::default_settings;

    fn settings(mode: ModifyMode) -> Settings {
        Settings {
            allowed_folders: vec!["C:\\Users\\me\\Docs".into(), "D:\\Proyectos\\".into()],
            allowed_apps: vec!["notepad.exe".into(), "Excel".into()],
            allowed_domains: vec![
                AllowedDomain {
                    domain: "app.asana.com".into(),
                    read_only: false,
                },
                AllowedDomain {
                    domain: "google.com".into(),
                    read_only: false,
                },
                AllowedDomain {
                    domain: "web.whatsapp.com".into(),
                    read_only: true,
                },
                AllowedDomain {
                    domain: "paypal.com".into(),
                    read_only: false,
                },
            ],
            modify_mode: mode,
            ..default_settings()
        }
    }

    struct Case {
        level: RiskLevel,
        category: ToolCategory,
        targets: Vec<Target>,
        tainted: bool,
        settings: Settings,
        action_text: Option<&'static str>,
    }

    impl Case {
        fn new(targets: Vec<Target>) -> Self {
            Case {
                level: RiskLevel::Read,
                category: ToolCategory::Fs,
                targets,
                tainted: false,
                settings: settings(ModifyMode::Confirm),
                action_text: None,
            }
        }
        fn level(mut self, l: RiskLevel) -> Self {
            self.level = l;
            self
        }
        fn cat(mut self, c: ToolCategory) -> Self {
            self.category = c;
            self
        }
        fn tainted(mut self) -> Self {
            self.tainted = true;
            self
        }
        fn settings(mut self, s: Settings) -> Self {
            self.settings = s;
            self
        }
        fn text(mut self, t: &'static str) -> Self {
            self.action_text = Some(t);
            self
        }
        fn eval(&self) -> Decision {
            evaluate_policy(&PolicyRequest {
                tool: "test.tool",
                level: self.level,
                category: self.category,
                targets: &self.targets,
                tainted: self.tainted,
                settings: &self.settings,
                action_text: self.action_text,
            })
        }
        fn kind(&self) -> &'static str {
            self.eval().kind()
        }
    }

    fn path(p: &str) -> Target {
        Target::Path(p.into())
    }
    fn url(u: &str) -> Target {
        Target::Url(u.into())
    }
    fn app(n: &str) -> Target {
        Target::App(n.into())
    }
    const DOC: &str = "C:\\Users\\me\\Docs\\a.txt";

    // --- risk levels (S4)
    #[test]
    fn allows_read_inside_an_authorized_folder_automatically() {
        assert_eq!(Case::new(vec![path(DOC)]).kind(), "allow");
    }

    #[test]
    fn asks_for_confirmation_on_modify_by_default() {
        assert_eq!(
            Case::new(vec![path(DOC)]).level(RiskLevel::Modify).kind(),
            "confirm"
        );
    }

    #[test]
    fn allows_modify_automatically_only_when_the_user_configured_auto() {
        let c = Case::new(vec![path(DOC)])
            .level(RiskLevel::Modify)
            .settings(settings(ModifyMode::Auto));
        assert_eq!(c.kind(), "allow");
    }

    #[test]
    fn forces_confirmation_on_modify_in_auto_mode_when_the_task_read_untrusted_content() {
        let c = Case::new(vec![path(DOC)])
            .level(RiskLevel::Modify)
            .tainted()
            .settings(settings(ModifyMode::Auto));
        assert_eq!(c.kind(), "confirm");
    }

    #[test]
    fn always_confirms_dangerous_actions_even_in_auto_mode() {
        let c = Case::new(vec![path(DOC)])
            .level(RiskLevel::Dangerous)
            .settings(settings(ModifyMode::Auto));
        assert_eq!(c.kind(), "confirm");
    }

    #[test]
    fn denies_blocked_level_tools_regardless_of_targets() {
        assert_eq!(Case::new(vec![]).level(RiskLevel::Blocked).kind(), "deny");
    }

    #[test]
    fn allows_a_read_without_targets_internal_agent_tools() {
        assert_eq!(Case::new(vec![]).cat(ToolCategory::Agent).kind(), "allow");
    }

    // --- folder allowlist (S7)
    #[test]
    fn denies_paths_outside_the_folder_allowlist() {
        for (label, p) in [
            (
                "outside any allowed folder",
                "C:\\Windows\\System32\\drivers\\etc\\hosts",
            ),
            (
                "path traversal escaping the folder",
                "C:\\Users\\me\\Docs\\..\\..\\Windows\\win.ini",
            ),
            (
                "sibling folder sharing a prefix",
                "C:\\Users\\me\\Docs2\\x.txt",
            ),
            ("relative path", "Docs\\a.txt"),
            ("UNC network path", "\\\\server\\share\\a.txt"),
            ("device namespace path", "\\\\?\\C:\\Users\\me\\Docs\\a.txt"),
            (
                "alternate data stream",
                "C:\\Users\\me\\Docs\\a.txt:secreto",
            ),
            ("empty path", ""),
        ] {
            assert_eq!(Case::new(vec![path(p)]).kind(), "deny", "{label}");
        }
    }

    #[test]
    fn matches_folders_case_insensitively_and_with_forward_slashes() {
        assert_eq!(
            Case::new(vec![path("c:/users/ME/docs/sub/a.txt")]).kind(),
            "allow"
        );
    }

    #[test]
    fn allows_the_allowed_folder_itself_with_trailing_separator_configured() {
        assert_eq!(Case::new(vec![path("D:\\Proyectos")]).kind(), "allow");
    }

    #[test]
    fn denies_when_any_one_of_several_targets_is_outside_the_allowlist() {
        let c = Case::new(vec![path(DOC), path("C:\\Temp\\a.txt")]).level(RiskLevel::Modify);
        assert_eq!(c.kind(), "deny");
    }

    #[test]
    fn denies_everything_when_no_folder_is_authorized() {
        let c = Case::new(vec![path(DOC)]).settings(Settings {
            allowed_folders: vec![],
            ..settings(ModifyMode::Confirm)
        });
        assert_eq!(c.kind(), "deny");
    }

    // --- apps allowlist (S7)
    #[test]
    fn allows_listed_apps_case_insensitively() {
        assert_eq!(
            Case::new(vec![app("EXCEL")]).cat(ToolCategory::App).kind(),
            "allow"
        );
    }

    #[test]
    fn denies_apps_not_in_the_list() {
        assert_eq!(
            Case::new(vec![app("regedit.exe")])
                .cat(ToolCategory::App)
                .kind(),
            "deny"
        );
    }

    // --- domain allowlist (S7)
    fn web(u: &str) -> Case {
        Case::new(vec![url(u)]).cat(ToolCategory::Web)
    }

    #[test]
    fn allows_an_exact_allowed_domain_over_https() {
        assert_eq!(web("https://app.asana.com/0/home").kind(), "allow");
    }

    #[test]
    fn allows_subdomains_of_an_allowed_domain() {
        assert_eq!(web("https://mail.google.com/mail/u/0").kind(), "allow");
    }

    #[test]
    fn denies_urls_that_are_not_allowlisted_or_malformed() {
        for (label, u) in [
            ("look-alike suffix", "https://mail.google.com.evil.example/"),
            ("look-alike prefix", "https://evilgoogle.com/"),
            ("not allowed", "https://example.org/"),
            ("non-web scheme", "file:///C:/Users/me/Docs/a.txt"),
            ("javascript scheme", "javascript:alert(1)"),
            ("credentials in URL", "https://user:pass@app.asana.com/"),
            ("malformed", "no es una url"),
        ] {
            assert_eq!(web(u).kind(), "deny", "{label}");
        }
    }

    #[test]
    fn allows_reads_on_a_read_only_domain() {
        assert_eq!(web("https://web.whatsapp.com/").kind(), "allow");
    }

    #[test]
    fn denies_writes_on_a_read_only_domain() {
        assert_eq!(
            web("https://web.whatsapp.com/")
                .level(RiskLevel::Dangerous)
                .kind(),
            "deny"
        );
    }

    #[test]
    fn most_specific_domain_wins() {
        let mut s = settings(ModifyMode::Confirm);
        s.allowed_domains = vec![
            AllowedDomain {
                domain: "example.com".into(),
                read_only: false,
            },
            AllowedDomain {
                domain: "ro.example.com".into(),
                read_only: true,
            },
        ];
        let c = web("https://x.ro.example.com/")
            .level(RiskLevel::Modify)
            .settings(s);
        assert_eq!(c.kind(), "deny");
    }

    // --- purchases (S5)
    #[test]
    fn denies_payment_domains_even_if_the_user_allowlisted_them() {
        assert_eq!(web("https://www.paypal.com/signin").kind(), "deny");
    }

    #[test]
    fn user_blocked_domains_deny_even_allowlisted_domains() {
        let s = Settings {
            allowed_domains: vec![AllowedDomain {
                domain: "tienda.example.com".into(),
                read_only: false,
            }],
            blocked_domains: vec!["example.com".into()],
            ..settings(ModifyMode::Confirm)
        };
        assert_eq!(
            web("https://tienda.example.com/x")
                .settings(s.clone())
                .kind(),
            "deny"
        );
        // Without the entry the same URL is allowed to be read.
        let free = Settings {
            blocked_domains: vec![],
            ..s
        };
        assert_eq!(
            web("https://tienda.example.com/x").settings(free).kind(),
            "allow"
        );
    }

    #[test]
    fn user_blocked_domains_apply_to_urls_inside_connector_arguments() {
        let s = Settings {
            blocked_domains: vec!["pagos.example.org".into()],
            ..settings(ModifyMode::Confirm)
        };
        let c = Case::new(vec![])
            .level(RiskLevel::Read)
            .cat(ToolCategory::Connector)
            .settings(s)
            .text("mcp_x_fetch {\"url\":\"https://www.pagos.example.org/a\"}");
        assert_eq!(c.kind(), "deny");
        let ok = Case::new(vec![])
            .level(RiskLevel::Read)
            .cat(ToolCategory::Connector)
            .text("mcp_x_fetch {\"url\":\"https://example.net/a\"}");
        assert_eq!(ok.kind(), "allow");
    }

    #[test]
    fn connector_arguments_with_financial_urls_or_purchase_text_are_denied() {
        let bank = Case::new(vec![])
            .level(RiskLevel::Read)
            .cat(ToolCategory::Connector)
            .text("mcp_x_fetch {\"url\":\"https://www.paypal.com/send\"}");
        assert_eq!(bank.kind(), "deny");
        let buy = Case::new(vec![])
            .level(RiskLevel::Read)
            .cat(ToolCategory::Connector)
            .text("mcp_x_do {\"label\":\"Comprar ahora\"}");
        assert_eq!(buy.kind(), "deny");
    }

    #[test]
    fn denies_banking_hosts() {
        let s = Settings {
            allowed_domains: vec![AllowedDomain {
                domain: "bbva.es".into(),
                read_only: false,
            }],
            ..settings(ModifyMode::Confirm)
        };
        assert_eq!(web("https://www.bbva.es/").settings(s).kind(), "deny");
    }

    #[test]
    fn denies_checkout_paths_on_an_allowed_domain() {
        assert_eq!(web("https://shop.google.com/checkout/step1").kind(), "deny");
    }

    #[test]
    fn denies_web_actions_whose_text_is_a_purchase() {
        let c = web("https://app.asana.com/")
            .level(RiskLevel::Dangerous)
            .text("Clic en \"Comprar ahora\"");
        assert_eq!(c.kind(), "deny");
    }

    #[test]
    fn does_not_treat_file_actions_mentioning_pago_as_purchases() {
        let c =
            Case::new(vec![path("C:\\Users\\me\\Docs\\pago-luz.pdf")]).text("Leer pago-luz.pdf");
        assert_eq!(c.kind(), "allow");
    }

    // --- reasons
    #[test]
    fn explains_denials_in_spanish() {
        match Case::new(vec![path("C:\\Windows\\win.ini")]).eval() {
            Decision::Deny { reason } => assert!(reason.contains("lista permitida"), "{reason}"),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn evaluation_is_deterministic() {
        let c = Case::new(vec![path(DOC)]).level(RiskLevel::Modify);
        assert_eq!(c.eval(), c.eval());
    }
}
