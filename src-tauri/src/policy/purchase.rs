//! Purchases, payments and banking are blocked (S5). This is a heuristic layer:
//! it cannot be disabled from settings and it runs before the allowlist, so an
//! allowlisted payment domain is still denied.

use regex::Regex;
use std::sync::OnceLock;
use url::Url;

const PAYMENT_DOMAINS: &[&str] = &[
    "paypal.com",
    "paypal.me",
    "stripe.com",
    "pay.google.com",
    "payments.google.com",
    "wallet.google.com",
    "mercadopago.com",
    "mercadopago.com.ar",
    "mercadopago.com.mx",
    "mercadopago.com.co",
    "mercadopago.cl",
    "klarna.com",
    "adyen.com",
    "squareup.com",
    "wise.com",
    "revolut.com",
    "n26.com",
    "bizum.es",
    "westernunion.com",
    "binance.com",
    "coinbase.com",
];

/// Host labels that indicate online banking.
const BANKING_HOST: &str = r"(?i)(^|[.-])(bank|banco|banca|bancaonline|bancanet|banking|ebanking|homebanking|bbva|santander|caixabank|bankinter|sabadell|bancolombia|banorte|banamex|citibanamex|itau|bradesco|galicia|macro|hsbc|scotiabank|chase|wellsfargo|citi|ing)([.-]|$)";

/// Any host containing a banking word ("mybank", "bancoestado", "bancamia") is treated as
/// banking: blocking a harmless site is preferable to letting a bank through (S5).
const BANKING_FRAGMENT: &str = r"(?i)(bank|banco|banca)";

const PURCHASE_PATH: &str = r"(?i)/(checkout|cart/pay|payment|payments|pago|pagos|pagar|comprar|buy|purchase|billing|order/place|placeorder|carrito/pago)(/|$|\?)";

// `(?-u:\b)` = ASCII word boundary, same as JavaScript's `\b`.
const PURCHASE_TEXT: &str = r"(?i)(?-u:\b)(pagar|pague|pagos?\s+ahora|comprar|compra\s+ahora|confirmar\s+(la\s+)?compra|finalizar\s+(la\s+)?compra|realizar\s+(el\s+)?pedido|tramitar\s+pedido|suscribirme|place\s+order|buy\s+now|pay\s+now|checkout|transferir\s+dinero|hacer\s+una\s+transferencia)(?-u:\b)";

fn re(cell: &'static OnceLock<Regex>, pattern: &str) -> &'static Regex {
    cell.get_or_init(|| Regex::new(pattern).expect("valid purchase regex"))
}

fn host_matches(host: &str, domain: &str) -> bool {
    host == domain || host.ends_with(&format!(".{domain}"))
}

pub fn is_financial_url(raw_url: &str) -> bool {
    is_financial_url_with(raw_url, &[])
}

/// Like [`is_financial_url`] plus the domains the user added in settings (`blockedDomains`).
/// The built-in rules always apply: the user list can only add to them.
pub fn is_financial_url_with(raw_url: &str, user_blocked: &[String]) -> bool {
    let Ok(parsed) = Url::parse(raw_url) else {
        return false;
    };
    let host = parsed.host_str().unwrap_or("").to_lowercase();
    let host = host.strip_suffix('.').unwrap_or(&host);
    if PAYMENT_DOMAINS.iter().any(|d| host_matches(host, d))
        || user_blocked
            .iter()
            .any(|d| host_matches(host, &d.trim().to_lowercase()))
    {
        return true;
    }
    let host = host.to_string();
    static BANK: OnceLock<Regex> = OnceLock::new();
    static PATH: OnceLock<Regex> = OnceLock::new();
    static FRAGMENT: OnceLock<Regex> = OnceLock::new();
    re(&BANK, BANKING_HOST).is_match(&host)
        || re(&FRAGMENT, BANKING_FRAGMENT).is_match(&host)
        || re(&PATH, PURCHASE_PATH).is_match(parsed.path())
}

/// True if any http(s) URL written inside `text` (tool arguments) is financial.
pub fn text_has_financial_url(text: &str, user_blocked: &[String]) -> bool {
    static URL: OnceLock<Regex> = OnceLock::new();
    re(&URL, r#"(?i)https?://[^\s"'<>\\]+"#)
        .find_iter(text)
        .any(|m| is_financial_url_with(m.as_str(), user_blocked))
}

pub fn is_purchase_text(text: &str) -> bool {
    static TEXT: OnceLock<Regex> = OnceLock::new();
    re(&TEXT, PURCHASE_TEXT).is_match(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flags_payment_domains_and_subdomains() {
        assert!(is_financial_url("https://www.paypal.com/signin"));
        assert!(is_financial_url("https://checkout.stripe.com/x"));
        assert!(!is_financial_url("https://notpaypal.com/"));
    }

    #[test]
    fn user_blocked_domains_extend_but_never_replace_the_built_in_list() {
        let extra = vec!["tienda.example".to_string()];
        assert!(is_financial_url_with(
            "https://www.tienda.example/x",
            &extra
        ));
        assert!(!is_financial_url_with(
            "https://othertienda.example/x",
            &extra
        ));
        assert!(!is_financial_url_with("https://app.asana.com/", &extra));
        assert!(is_financial_url_with("https://www.paypal.com/", &[]));
        assert!(is_financial_url_with("https://www.paypal.com/", &extra));
    }

    #[test]
    fn finds_financial_urls_inside_free_text() {
        let extra = vec!["tienda.example".to_string()];
        assert!(text_has_financial_url(
            "go https://www.paypal.com/x now",
            &[]
        ));
        assert!(text_has_financial_url(
            "{\"u\":\"https://a.tienda.example/p\"}",
            &extra
        ));
        assert!(!text_has_financial_url(
            "{\"u\":\"https://a.tienda.example/p\"}",
            &[]
        ));
        assert!(!text_has_financial_url("sin enlaces", &extra));
    }

    #[test]
    fn flags_banking_hosts_and_checkout_paths() {
        assert!(is_financial_url("https://www.bbva.es/"));
        assert!(is_financial_url("https://online-banking.example.org/"));
        assert!(is_financial_url("https://shop.google.com/checkout/step1"));
        assert!(!is_financial_url("https://app.asana.com/0/home"));
        assert!(!is_financial_url("no es una url"));
    }

    #[test]
    fn flags_unlisted_bank_hosts_by_name_fragment() {
        // Verifier repro: neutral wording on an unlisted bank host must still be blocked.
        assert!(is_financial_url("https://mybank.example/transfer"));
        assert!(is_financial_url("https://www.bancoestado.cl/"));
        assert!(is_financial_url("https://bancamia.com.co/saldo"));
        assert!(is_financial_url("https://ebankingportal.example.com/"));
        assert!(!is_financial_url("https://mail.google.com/mail/u/0"));
        assert!(!is_financial_url("https://app.asana.com/0/home"));
    }

    #[test]
    fn flags_purchase_text_only_as_whole_words() {
        assert!(is_purchase_text("Clic en \"Comprar ahora\""));
        assert!(is_purchase_text("Finalizar la compra"));
        assert!(is_purchase_text("Pay now"));
        assert!(!is_purchase_text("Leer pago-luz.pdf"));
        assert!(!is_purchase_text("Abrir carpeta de compras antiguas"));
    }
}
