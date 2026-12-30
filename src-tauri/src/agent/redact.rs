//! Secrets never reach the model, the audit log or the UI through tool output (S9).

use regex::Regex;
use std::sync::OnceLock;

pub const MASK: &str = "[REDACTADO]";

struct Patterns {
    anthropic: Regex,
    generic_sk: Regex,
    tokens: Regex,
    bearer: Regex,
    assignment: Regex,
}

fn patterns() -> &'static Patterns {
    static P: OnceLock<Patterns> = OnceLock::new();
    P.get_or_init(|| Patterns {
        anthropic: Regex::new(r"sk-ant-[A-Za-z0-9_\-]{8,}").expect("re"),
        generic_sk: Regex::new(r"\bsk-[A-Za-z0-9_\-]{20,}").expect("re"),
        tokens: Regex::new(r"\b(?:ghp|gho|ghs|github_pat|xox[abprs])[_-][A-Za-z0-9_\-]{20,}").expect("re"),
        bearer: Regex::new(r"(?i)\bbearer\s+[A-Za-z0-9._~+/=\-]{16,}").expect("re"),
        assignment: Regex::new(
            r#"(?i)\b(api[_\-\s]?key|apikey|token|secret|passwd|password|contraseña|clave|pwd)(\s*[:=]\s*)("[^"]*"|'[^']*'|\S+)"#,
        )
        .expect("re"),
    })
}

pub fn redact(text: &str) -> String {
    let p = patterns();
    let t = p.anthropic.replace_all(text, MASK);
    let t = p.generic_sk.replace_all(&t, MASK);
    let t = p.tokens.replace_all(&t, MASK);
    let t = p.bearer.replace_all(&t, format!("Bearer {MASK}"));
    p.assignment
        .replace_all(&t, format!("${{1}}${{2}}{MASK}"))
        .into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacts_anthropic_and_generic_keys() {
        let t = redact(
            "la clave es sk-ant-api03-ABCDEFGH12345678 y sk-proj-abcdefghijklmnopqrstuvwx fin",
        );
        assert!(!t.contains("ABCDEFGH"), "{t}");
        assert!(!t.contains("abcdefghijklmnop"), "{t}");
        assert!(t.contains(MASK));
    }

    #[test]
    fn redacts_password_assignments_in_spanish_and_english() {
        assert_eq!(redact("password=hunter2 ok"), format!("password={MASK} ok"));
        assert_eq!(
            redact("contraseña: \"mi clave\" fin"),
            format!("contraseña: {MASK} fin")
        );
        assert_eq!(redact("API_KEY = abc123"), format!("API_KEY = {MASK}"));
    }

    #[test]
    fn redacts_bearer_and_service_tokens() {
        let t = redact(
            "Authorization: Bearer abcdefghijklmnop1234567890 ghp_abcdefghijklmnopqrstuvwxyz",
        );
        assert!(!t.contains("abcdefghijklmnop1234"), "{t}");
        assert!(!t.contains("ghp_abcdef"), "{t}");
    }

    #[test]
    fn leaves_normal_text_untouched() {
        let s = "Mover 3 archivos a la carpeta Informes. El token de la tarea terminó.";
        assert_eq!(redact(s), s);
    }
}
