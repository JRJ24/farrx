//! Confirmations while the window is hidden (S6, S23): routines run in the tray, so when one
//! needs the user it raises a Windows notification. It never approves anything: the
//! confirmation stays pending in the window and the broker's timeout still rejects it.

use std::sync::Arc;

use crate::tools::Notifier;
use crate::types::ConfirmationRequest;

/// Longest action text placed in the notification.
const MAX_ACTION_CHARS: usize = 200;

/// The notification text: "Farrx necesita tu confirmación: <action>".
pub fn confirm_message(action: &str) -> String {
    let flat = action.split_whitespace().collect::<Vec<_>>().join(" ");
    let shown: String = if flat.chars().count() > MAX_ACTION_CHARS {
        format!(
            "{}…",
            flat.chars().take(MAX_ACTION_CHARS).collect::<String>()
        )
    } else {
        flat
    };
    format!("Farrx necesita tu confirmación: {shown}")
}

pub struct HiddenConfirmNotice {
    notifier: Arc<dyn Notifier>,
    window_visible: Box<dyn Fn() -> bool + Send + Sync>,
}

impl HiddenConfirmNotice {
    pub fn new(
        notifier: Arc<dyn Notifier>,
        window_visible: Box<dyn Fn() -> bool + Send + Sync>,
    ) -> Self {
        Self {
            notifier,
            window_visible,
        }
    }

    /// Call for every confirmation request; notifies only when the user cannot see the window.
    pub fn on_request(&self, request: &ConfirmationRequest) {
        if !(self.window_visible)() {
            let _ = self
                .notifier
                .notify("Farrx", &confirm_message(&request.action));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Mutex;

    use super::*;
    use crate::types::RiskLevel;

    #[derive(Default)]
    struct Recorder(Mutex<Vec<(String, String)>>);
    impl Notifier for Recorder {
        fn notify(&self, title: &str, body: &str) -> Result<(), String> {
            self.0.lock().unwrap().push((title.into(), body.into()));
            Ok(())
        }
    }

    struct Failing;
    impl Notifier for Failing {
        fn notify(&self, _: &str, _: &str) -> Result<(), String> {
            Err("sin permiso".into())
        }
    }

    fn request(action: &str) -> ConfirmationRequest {
        ConfirmationRequest {
            id: "i".into(),
            task_id: "t".into(),
            tool: "fs_delete".into(),
            action: action.into(),
            target: "C:\\Docs\\a.txt".into(),
            level: RiskLevel::Dangerous,
            reason: "r".into(),
            details: "{\"clave\": 1}".into(),
        }
    }

    #[test]
    fn a_hidden_window_gets_a_notification_with_the_action() {
        let rec = Arc::new(Recorder::default());
        let notice = HiddenConfirmNotice::new(rec.clone(), Box::new(|| false));
        notice.on_request(&request("Enviar a la papelera"));
        let sent = rec.0.lock().unwrap().clone();
        assert_eq!(
            sent,
            [(
                "Farrx".to_string(),
                "Farrx necesita tu confirmación: Enviar a la papelera".to_string()
            )]
        );
    }

    #[test]
    fn a_visible_window_gets_no_notification() {
        let rec = Arc::new(Recorder::default());
        let visible = Arc::new(AtomicBool::new(true));
        let v = visible.clone();
        let notice =
            HiddenConfirmNotice::new(rec.clone(), Box::new(move || v.load(Ordering::SeqCst)));
        notice.on_request(&request("x"));
        assert!(rec.0.lock().unwrap().is_empty());
        visible.store(false, Ordering::SeqCst);
        notice.on_request(&request("x"));
        assert_eq!(rec.0.lock().unwrap().len(), 1);
    }

    #[test]
    fn the_message_is_one_bounded_line_without_details() {
        let m = confirm_message("Mover\narchivos\r\na   Informes");
        assert_eq!(
            m,
            "Farrx necesita tu confirmación: Mover archivos a Informes"
        );
        let long = confirm_message(&"a".repeat(500));
        assert!(long.chars().count() < 260);
        assert!(long.ends_with('…'));
    }

    #[test]
    fn a_failing_notifier_never_breaks_the_confirmation() {
        let notice = HiddenConfirmNotice::new(Arc::new(Failing), Box::new(|| false));
        notice.on_request(&request("x")); // must not panic
    }
}
