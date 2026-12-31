//! What a UI control's label says about its effect (S4, S5): purchase/payment labels are
//! refused outright; send/publish/delete/accept-like labels need `ui_click_dangerous`.

use std::sync::OnceLock;

use regex::Regex;

use crate::policy::purchase::is_purchase_text;

pub const PURCHASE_MESSAGE: &str =
    "Las compras, los pagos y las operaciones bancarias están bloqueados.";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LabelClass {
    Plain,
    /// Sends, publishes, deletes, accepts, invites… or has no name (unknown effect).
    Dangerous,
    /// Purchase, payment or banking.
    Purchase,
}

const DANGEROUS_WORDS: &str = r"(?i)(?-u:\b)(envi|send|public|publish|post(ear|ed)?\b|elimin|borr|delet|remov|supr|acept|accept|invit|submit|reenvi|forward|compart|share|confirm|aprobar|approve|firmar|sign\b|formatear|format\b|desinstal|uninstall|vaciar|empty\b|\bok\b)";

pub fn classify_label(label: &str) -> LabelClass {
    let t = label.trim();
    if t.is_empty() {
        return LabelClass::Dangerous;
    }
    if is_purchase_text(t) {
        return LabelClass::Purchase;
    }
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(DANGEROUS_WORDS).expect("ui label regex"));
    if re.is_match(t) {
        LabelClass::Dangerous
    } else {
        LabelClass::Plain
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn purchase_labels_are_purchase() {
        for l in [
            "Comprar ahora",
            "Pagar",
            "Buy now",
            "Finalizar compra",
            "Place order",
        ] {
            assert_eq!(classify_label(l), LabelClass::Purchase, "{l}");
        }
    }

    #[test]
    fn send_delete_like_labels_are_dangerous() {
        for l in [
            "Enviar",
            "Send",
            "Publicar",
            "Eliminar archivo",
            "Delete",
            "Borrar",
            "Aceptar",
            "Accept",
            "Invitar",
            "Compartir",
            "OK",
            "",
            "   ",
        ] {
            assert_eq!(classify_label(l), LabelClass::Dangerous, "{l:?}");
        }
    }

    #[test]
    fn ordinary_labels_are_plain() {
        for l in [
            "Archivo",
            "No guardar",
            "Cancelar",
            "Cerrar",
            "Editar",
            "Aa",
            "Buscar",
            "Siguiente",
            "Don't Save",
        ] {
            assert_eq!(classify_label(l), LabelClass::Plain, "{l}");
        }
    }
}
