//! Classification of a page element from the sidecar's `describe` (PROTOCOL.md):
//! purchase/payment -> blocked (S5); send/publish/delete/accept/invite/submit -> dangerous.

use std::sync::OnceLock;

use regex::Regex;
use serde_json::Value;

use crate::browser::{page_of, Page};
use crate::policy::purchase::{is_financial_url, is_purchase_text};

#[derive(Debug, Clone)]
pub struct Described {
    pub page: Page,
    pub name: String,
    pub text: String,
    pub role: String,
    pub tag: String,
    /// Input type (`button`, `image`, `submit`…), empty when unknown.
    pub input_type: String,
    /// Optional describe fields (absent = unknown, treated conservatively by web_navigate).
    pub in_form: bool,
    pub in_list_row: bool,
    pub is_editable: bool,
    pub is_submit: bool,
    pub is_password: bool,
    pub is_otp: bool,
    pub href: Option<String>,
    pub form_action: Option<String>,
}

impl Described {
    pub fn from_value(v: &Value) -> Result<Self, String> {
        let s = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_string);
        let b = |k: &str| v.get(k).and_then(Value::as_bool).unwrap_or(false);
        Ok(Self {
            page: page_of(v).ok_or("Respuesta no válida del navegador: falta la página.")?,
            name: s("name").unwrap_or_default(),
            text: s("text").unwrap_or_default(),
            role: s("role").unwrap_or_default().to_lowercase(),
            tag: s("tag").unwrap_or_default().to_lowercase(),
            input_type: s("type").unwrap_or_default().to_lowercase(),
            in_form: b("inForm"),
            in_list_row: b("inListRow"),
            is_editable: b("isEditable"),
            is_submit: b("isSubmit"),
            is_password: b("isPassword"),
            is_otp: b("isOtp"),
            href: s("href"),
            form_action: s("formAction"),
        })
    }

    /// Short, single-line label of the element (what the user sees in confirmations).
    pub fn label(&self) -> String {
        let raw = if self.name.trim().is_empty() {
            &self.text
        } else {
            &self.name
        };
        let label = one_line(raw, 80);
        if label.is_empty() {
            "(sin nombre)".into()
        } else {
            label
        }
    }

    /// Everything the purchase guard should read for this element.
    pub fn guard_text(&self) -> String {
        format!("{} {}", self.name, self.text)
    }
}

pub fn one_line(s: &str, max: usize) -> String {
    let flat: String = s
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if flat.chars().count() > max {
        format!("{}…", flat.chars().take(max).collect::<String>())
    } else {
        flat
    }
}

/// Words of actions that change something: web_navigate never clicks these.
const NAV_ACTION_WORDS: &str = r"(?i)(?-u:\b)(envi|send|public|publish|post(ear|ed)?\b|elimin|delet|remov|borr|archivar|archive\b|marcar|(?-u:\b)mark\b|acept|accept|(?-u:\b)join\b|unirse|unete|únete|seguir|sigue|follow|like\b|me gusta|suscrib|subscri|respond|repl(y|ies)|reenvi|forward|llamar|llamada|call\b|bloque|block\b|report|pagar|pago|pay\b|comprar|compra|buy\b|purchase|invit|compart|share|confirm|aprobar|approve|firmar|sign\b|submit|guardar|save\b|cancel|silenci|mute\b|vaciar|clear\b|edit|salir|logout|log out)";

const NAV_ROLES: [&str; 7] = [
    "link", "listitem", "row", "gridcell", "tab", "option", "treeitem",
];
const EDITABLE_ROLES: [&str; 9] = [
    "textbox",
    "searchbox",
    "combobox",
    "spinbutton",
    "checkbox",
    "radio",
    "switch",
    "slider",
    "menuitemcheckbox",
];

/// Why `web_navigate` must refuse this element (None = it is plain navigation): only links,
/// list/grid rows, tabs, options and tree items that are not submit, not in a form, not
/// editable and whose label is no action word.
pub fn navigation_refusal(d: &Described) -> Option<String> {
    let label = d.label();
    let not_nav = |why: &str| {
        Some(format!(
            "web_navigate solo abre enlaces, chats, filas y pestañas; «{label}» {why}. Si debes actuar, usa web_click (modifica) o web_submit (envía; siempre pide confirmación)."
        ))
    };
    if d.is_submit || d.in_form || d.form_action.is_some() {
        return not_nav("pertenece a un formulario");
    }
    if d.is_password
        || d.is_otp
        || d.is_editable
        || EDITABLE_ROLES.contains(&d.role.as_str())
        || matches!(d.tag.as_str(), "input" | "textarea" | "select")
    {
        return not_nav("es un campo editable");
    }
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(NAV_ACTION_WORDS).expect("nav regex"));
    if re.is_match(&d.guard_text()) {
        return not_nav("parece una acción (enviar, borrar, archivar, seguir…)");
    }
    let nav = d.tag == "a"
        || NAV_ROLES.contains(&d.role.as_str())
        || (d.role == "button" && d.in_list_row);
    if nav {
        None
    } else {
        not_nav("no es un elemento de navegación")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Class {
    Plain,
    /// Sends, publishes, deletes, accepts, invites or submits a form.
    Submit,
    /// Purchase, payment or banking.
    Purchase,
}

const SUBMIT_WORDS: &str = r"(?i)(?-u:\b)(envi|send|public|publish|post(ear|ed)?\b|elimin|borr|delet|remov|acept|accept|invit|submit|reenvi|forward|compart|share|confirm|aprobar|approve|firmar|sign\b)";

pub fn classify(d: &Described) -> Class {
    let guard = d.guard_text();
    if is_purchase_text(&guard)
        || d.href.as_deref().is_some_and(is_financial_url)
        || d.form_action.as_deref().is_some_and(is_financial_url)
    {
        return Class::Purchase;
    }
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(SUBMIT_WORDS).expect("submit regex"));
    if d.is_submit || re.is_match(&guard) {
        Class::Submit
    } else {
        Class::Plain
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn d(name: &str, submit: bool, href: Option<&str>) -> Described {
        Described::from_value(&json!({
            "name": name, "text": name, "isSubmit": submit, "href": href,
            "page": {"url": "https://app.asana.com/", "title": "", "challenge": null}
        }))
        .unwrap()
    }

    #[test]
    fn purchase_wins_over_submit() {
        assert_eq!(classify(&d("Comprar ahora", true, None)), Class::Purchase);
        assert_eq!(
            classify(&d("Ver", false, Some("https://www.paypal.com/x"))),
            Class::Purchase
        );
    }

    #[test]
    fn sending_words_and_submit_buttons_are_submit_class() {
        for n in [
            "Enviar",
            "Send",
            "Publicar",
            "Eliminar tarea",
            "Delete",
            "Aceptar",
            "Invitar",
        ] {
            assert_eq!(classify(&d(n, false, None)), Class::Submit, "{n}");
        }
        assert_eq!(classify(&d("Guardar", true, None)), Class::Submit);
        // A reply button that submits a form is still a submit; one that only opens the
        // composer ("Responder") is not.
        assert_eq!(classify(&d("Responder", true, None)), Class::Submit);
    }

    #[test]
    fn ordinary_elements_are_plain() {
        for n in [
            "Guardar",
            "Ir a tablero",
            "Chat Ana",
            "Siguiente",
            "Responder",
            "Reply",
        ] {
            assert_eq!(classify(&d(n, false, None)), Class::Plain, "{n}");
        }
    }
}
