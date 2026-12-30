//! Start with Windows (L12): Farrx launches minimized in the tray so routines run even
//! with the window closed. The user can turn it off in Configuración.

/// Argument the autostart entry passes; the app then starts hidden in the tray.
pub const MINIMIZED_ARG: &str = "--minimized";

/// True when the process was launched with `--minimized`.
pub fn launched_minimized<I, S>(args: I) -> bool
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    args.into_iter().any(|a| a.as_ref() == MINIMIZED_ARG)
}

/// The operating-system autostart entry (injected so the logic is testable).
pub trait AutostartControl {
    fn is_enabled(&self) -> Result<bool, String>;
    fn enable(&self) -> Result<(), String>;
    fn disable(&self) -> Result<(), String>;
}

/// Makes the entry match `want`, touching the system only when it differs.
pub fn apply(control: &dyn AutostartControl, want: bool) -> Result<(), String> {
    let enabled = control
        .is_enabled()
        .map_err(|e| format!("No se pudo leer el inicio con Windows: {e}"))?;
    if enabled == want {
        return Ok(());
    }
    let result = if want {
        control.enable()
    } else {
        control.disable()
    };
    result.map_err(|e| {
        format!(
            "No se pudo {} el inicio con Windows: {e}",
            if want { "activar" } else { "desactivar" }
        )
    })
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};

    use super::*;

    struct Fake {
        enabled: Cell<bool>,
        calls: RefCell<Vec<&'static str>>,
        fail: bool,
    }
    impl Fake {
        fn new(enabled: bool, fail: bool) -> Self {
            Self {
                enabled: Cell::new(enabled),
                calls: RefCell::default(),
                fail,
            }
        }
    }
    impl AutostartControl for Fake {
        fn is_enabled(&self) -> Result<bool, String> {
            Ok(self.enabled.get())
        }
        fn enable(&self) -> Result<(), String> {
            self.calls.borrow_mut().push("enable");
            if self.fail {
                return Err("denegado".into());
            }
            self.enabled.set(true);
            Ok(())
        }
        fn disable(&self) -> Result<(), String> {
            self.calls.borrow_mut().push("disable");
            self.enabled.set(false);
            Ok(())
        }
    }

    #[test]
    fn minimized_is_detected_from_the_launch_arguments() {
        assert!(launched_minimized(["farrx.exe", "--minimized"]));
        assert!(launched_minimized(vec!["--minimized".to_string()]));
        assert!(!launched_minimized(["farrx.exe"]));
        assert!(!launched_minimized([
            "farrx.exe",
            "--minimized=false",
            "minimized"
        ]));
    }

    #[test]
    fn apply_only_changes_what_differs() {
        let f = Fake::new(false, false);
        apply(&f, true).unwrap();
        assert!(f.enabled.get());
        apply(&f, true).unwrap();
        apply(&f, false).unwrap();
        apply(&f, false).unwrap();
        assert!(!f.enabled.get());
        assert_eq!(*f.calls.borrow(), ["enable", "disable"]);
    }

    #[test]
    fn a_failure_is_reported_in_spanish() {
        let f = Fake::new(false, true);
        let e = apply(&f, true).unwrap_err();
        assert!(
            e.starts_with("No se pudo activar el inicio con Windows"),
            "{e}"
        );
        assert!(!f.enabled.get());
    }
}
