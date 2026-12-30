//! Code-enforced confirmation (S6). A tool that needs confirmation only runs when
//! `request` resolves `true`, which only happens through `respond(id, true)` from
//! the user's UI. Cancellation (stop button) and timeout always resolve `false`.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;

use crate::types::{ConfirmationRequest, RiskLevel};

pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(5 * 60);

/// A confirmation request before it gets its id.
#[derive(Debug, Clone)]
pub struct NewConfirmation {
    pub task_id: String,
    pub tool: String,
    pub action: String,
    pub target: String,
    pub level: RiskLevel,
    pub reason: String,
    pub details: String,
}

type Publish = Box<dyn Fn(ConfirmationRequest) + Send + Sync>;
type OnResolved = Box<dyn Fn(&str, bool) + Send + Sync>;

pub struct ConfirmationBroker {
    pending: Mutex<HashMap<String, oneshot::Sender<bool>>>,
    publish: Publish,
    on_resolved: Option<OnResolved>,
    timeout: Duration,
}

impl ConfirmationBroker {
    pub fn new(publish: Publish, timeout: Duration, on_resolved: Option<OnResolved>) -> Arc<Self> {
        Arc::new(Self {
            pending: Mutex::new(HashMap::new()),
            publish,
            on_resolved,
            timeout,
        })
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, oneshot::Sender<bool>>> {
        self.pending.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Resolves the request once; later calls for the same id return `false`.
    fn finish(&self, id: &str, approved: bool) -> bool {
        let Some(tx) = self.lock().remove(id) else {
            return false;
        };
        if let Some(cb) = &self.on_resolved {
            cb(id, approved);
        }
        let _ = tx.send(approved);
        true
    }

    pub async fn request(&self, input: NewConfirmation, cancel: &CancellationToken) -> bool {
        if cancel.is_cancelled() {
            return false;
        }
        let id = uuid::Uuid::new_v4().to_string();
        let (tx, mut rx) = oneshot::channel();
        self.lock().insert(id.clone(), tx);
        (self.publish)(ConfirmationRequest {
            id: id.clone(),
            task_id: input.task_id,
            tool: input.tool,
            action: input.action,
            target: input.target,
            level: input.level,
            reason: input.reason,
            details: input.details,
        });
        tokio::select! {
            r = &mut rx => return r.unwrap_or(false),
            _ = cancel.cancelled() => {}
            _ = tokio::time::sleep(self.timeout) => {}
        }
        self.finish(&id, false);
        // A concurrent `respond` may have won the race; never lose its answer.
        rx.await.unwrap_or(false)
    }

    /// Returns `false` when the id is unknown or already resolved.
    pub fn respond(&self, id: &str, approved: bool) -> bool {
        self.finish(id, approved)
    }

    pub fn reject_all(&self) {
        let ids: Vec<String> = self.lock().keys().cloned().collect();
        for id in ids {
            self.finish(&id, false);
        }
    }

    pub fn pending_count(&self) -> usize {
        self.lock().len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::sync::mpsc;

    fn base() -> NewConfirmation {
        NewConfirmation {
            task_id: "t1".into(),
            tool: "fs.delete".into(),
            action: "Enviar a la papelera".into(),
            target: "C:\\Users\\me\\Docs\\a.txt".into(),
            level: RiskLevel::Dangerous,
            reason: "Borrar requiere confirmación".into(),
            details: "{\"path\":\"C:\\\\Users\\\\me\\\\Docs\\\\a.txt\"}".into(),
        }
    }

    fn broker(
        timeout: Duration,
    ) -> (
        Arc<ConfirmationBroker>,
        mpsc::UnboundedReceiver<ConfirmationRequest>,
    ) {
        let (tx, rx) = mpsc::unbounded_channel();
        let b = ConfirmationBroker::new(Box::new(move |r| drop(tx.send(r))), timeout, None);
        (b, rx)
    }

    #[tokio::test]
    async fn publishes_the_exact_action_and_target_and_resolves_true_when_approved() {
        let (b, mut rx) = broker(Duration::from_secs(60));
        let b2 = b.clone();
        let pending =
            tokio::spawn(async move { b2.request(base(), &CancellationToken::new()).await });
        let sent = rx.recv().await.unwrap();
        assert_eq!(sent.action, base().action);
        assert_eq!(sent.target, base().target);
        assert_eq!(sent.details, base().details);
        assert_eq!(sent.level, RiskLevel::Dangerous);
        assert!(b.respond(&sent.id, true));
        assert!(pending.await.unwrap());
    }

    #[tokio::test]
    async fn resolves_false_when_rejected() {
        let (b, mut rx) = broker(Duration::from_secs(60));
        let b2 = b.clone();
        let pending =
            tokio::spawn(async move { b2.request(base(), &CancellationToken::new()).await });
        let sent = rx.recv().await.unwrap();
        b.respond(&sent.id, false);
        assert!(!pending.await.unwrap());
    }

    #[tokio::test]
    async fn ignores_responses_for_unknown_ids_and_second_responses() {
        let (b, mut rx) = broker(Duration::from_secs(60));
        let b2 = b.clone();
        let pending =
            tokio::spawn(async move { b2.request(base(), &CancellationToken::new()).await });
        let sent = rx.recv().await.unwrap();
        assert!(!b.respond("00000000-0000-4000-8000-000000000000", true));
        assert!(b.respond(&sent.id, false));
        assert!(!b.respond(&sent.id, true));
        assert!(!pending.await.unwrap());
    }

    #[tokio::test]
    async fn rejects_false_when_the_task_is_cancelled_by_the_stop_button() {
        let (b, mut rx) = broker(Duration::from_secs(60));
        let token = CancellationToken::new();
        let (b2, t2) = (b.clone(), token.clone());
        let pending = tokio::spawn(async move { b2.request(base(), &t2).await });
        rx.recv().await.unwrap();
        token.cancel();
        assert!(!pending.await.unwrap());
        assert_eq!(b.pending_count(), 0);
    }

    #[tokio::test]
    async fn rejects_immediately_when_the_token_is_already_cancelled() {
        let (b, mut rx) = broker(Duration::from_secs(60));
        let token = CancellationToken::new();
        token.cancel();
        assert!(!b.request(base(), &token).await);
        assert!(rx.try_recv().is_err(), "nothing must be published");
    }

    #[tokio::test]
    async fn rejects_false_on_timeout_instead_of_approving() {
        let (b, _rx) = broker(Duration::from_millis(30));
        assert!(!b.request(base(), &CancellationToken::new()).await);
        assert_eq!(b.pending_count(), 0);
    }

    #[tokio::test]
    async fn notifies_listeners_when_a_request_is_resolved() {
        let resolved: Arc<Mutex<Vec<(String, bool)>>> = Arc::default();
        let (tx, mut rx) = mpsc::unbounded_channel();
        let r2 = resolved.clone();
        let b = ConfirmationBroker::new(
            Box::new(move |r| drop(tx.send(r))),
            Duration::from_secs(60),
            Some(Box::new(move |id, ok| {
                r2.lock().unwrap().push((id.to_string(), ok))
            })),
        );
        let b2 = b.clone();
        let pending =
            tokio::spawn(async move { b2.request(base(), &CancellationToken::new()).await });
        let sent = rx.recv().await.unwrap();
        b.respond(&sent.id, true);
        pending.await.unwrap();
        assert_eq!(*resolved.lock().unwrap(), vec![(sent.id, true)]);
    }

    #[tokio::test]
    async fn reject_all_resolves_every_pending_request_as_false() {
        let (b, mut rx) = broker(Duration::from_secs(60));
        let mut handles = vec![];
        for _ in 0..2 {
            let b2 = b.clone();
            handles.push(tokio::spawn(async move {
                b2.request(base(), &CancellationToken::new()).await
            }));
        }
        rx.recv().await.unwrap();
        rx.recv().await.unwrap();
        b.reject_all();
        for h in handles {
            assert!(!h.await.unwrap());
        }
        assert_eq!(b.pending_count(), 0);
    }
}
