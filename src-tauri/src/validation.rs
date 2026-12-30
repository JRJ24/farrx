//! Input validation for every command (S10). Limits mirror the Electron `ipc.ts`.

pub const MAX_TEXT: usize = 20_000;

pub fn validate_text(text: &str) -> Result<String, String> {
    let t = text.trim();
    let n = t.chars().count();
    if n == 0 {
        return Err("Escribe un mensaje.".into());
    }
    if n > MAX_TEXT {
        return Err(format!(
            "El mensaje es demasiado largo (máximo {MAX_TEXT} caracteres)."
        ));
    }
    Ok(t.to_string())
}

/// Hyphenated UUID only (8-4-4-4-12), like `z.string().uuid()`.
pub fn validate_uuid(id: &str) -> Result<(), String> {
    let ok = id.len() == 36 && uuid::Uuid::parse_str(id).is_ok();
    if ok {
        Ok(())
    } else {
        Err("Identificador no válido.".into())
    }
}

pub fn validate_page(limit: i64, offset: i64) -> Result<(), String> {
    if !(1..=500).contains(&limit) {
        return Err("El límite debe estar entre 1 y 500.".into());
    }
    if offset < 0 {
        return Err("El desplazamiento no puede ser negativo.".into());
    }
    Ok(())
}

pub fn validate_api_key(key: &str) -> Result<String, String> {
    let k = key.trim();
    let n = k.chars().count();
    if !(20..=500).contains(&n) {
        return Err("La clave de API debe tener entre 20 y 500 caracteres.".into());
    }
    if k.chars().any(char::is_whitespace) {
        return Err("La clave de API no puede contener espacios.".into());
    }
    Ok(k.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_is_trimmed_and_bounded() {
        assert_eq!(validate_text("  hola ").unwrap(), "hola");
        assert!(validate_text("   ").is_err());
        assert!(validate_text(&"a".repeat(MAX_TEXT)).is_ok());
        assert!(validate_text(&"a".repeat(MAX_TEXT + 1)).is_err());
    }

    #[test]
    fn uuid_must_be_hyphenated() {
        assert!(validate_uuid("00000000-0000-4000-8000-000000000000").is_ok());
        assert!(validate_uuid("00000000000040008000000000000000").is_err());
        assert!(validate_uuid("{00000000-0000-4000-8000-000000000000}").is_err());
        assert!(validate_uuid("../etc").is_err());
        assert!(validate_uuid("").is_err());
    }

    #[test]
    fn page_limits() {
        assert!(validate_page(1, 0).is_ok());
        assert!(validate_page(500, 10).is_ok());
        assert!(validate_page(0, 0).is_err());
        assert!(validate_page(501, 0).is_err());
        assert!(validate_page(10, -1).is_err());
    }

    #[test]
    fn api_key_length_and_whitespace() {
        assert!(validate_api_key(&format!("  {}  ", "k".repeat(20))).is_ok());
        assert!(validate_api_key(&"k".repeat(19)).is_err());
        assert!(validate_api_key(&"k".repeat(501)).is_err());
        assert!(validate_api_key("aaaaaaaaaa aaaaaaaaaaaa").is_err());
    }
}
