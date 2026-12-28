//! Live updates to the browser as server-sent events.
use super::login::Key;
use axum::{
    body::{Body, Bytes},
    http::header,
    response::{IntoResponse, Response},
};
use serde_json::{json, Value};
use std::{convert::Infallible, sync::Arc, time::Duration};
use tokio::sync::broadcast::{channel, error::RecvError, Sender};

const WAITING: usize = 1024;
/// Also how soon an open stream notices that its session ended.
const PULSE: Duration = Duration::from_secs(15);

struct Event {
    /// Only for this session; none is for all.
    to: Option<Key>,
    text: Bytes,
}
#[derive(Clone)]
pub struct Events(Sender<Arc<Event>>);

impl Events {
    pub fn new() -> Self {
        Self(channel(WAITING).0)
    }
    pub fn send_all(&self, name: &str, payload: &Value) {
        self.send(None, name, payload);
    }
    pub fn send_one(&self, to: Key, name: &str, payload: &Value) {
        self.send(Some(to), name, payload);
    }
    fn send(&self, to: Option<Key>, name: &str, payload: &Value) {
        // JSON has no raw line breaks, so one data line is enough.
        let text = json!({ "event": name, "payload": payload }).to_string();
        let _ = self.0.send(Arc::new(Event {
            to,
            text: format!("data: {text}\n\n").into(),
        }));
    }
    /// Starts with `ready`. `missed` tells the page to read its state again, after a gap.
    pub fn stream(&self, key: Key, alive: impl Fn() -> bool + Send + 'static) -> Response {
        let receiver = self.0.subscribe();
        let start = Bytes::from_static(b"data: {\"event\":\"ready\",\"payload\":null}\n\n");
        let stream = futures_util::stream::unfold(
            (receiver, alive, Some(start)),
            move |(mut receiver, alive, mut start)| async move {
                if let Some(start) = start.take() {
                    return Some((Ok::<_, Infallible>(start), (receiver, alive, None)));
                }
                let pulse = tokio::time::Instant::now() + PULSE;
                let part = loop {
                    let next = tokio::time::timeout_at(pulse, receiver.recv()).await;
                    if !alive() {
                        return None;
                    }
                    match next {
                        Err(_) => break Bytes::from_static(b": pulse\n\n"),
                        Ok(Ok(event)) if event.to.is_none_or(|to| to == key) => {
                            break event.text.clone()
                        }
                        Ok(Ok(_)) => {}
                        Ok(Err(RecvError::Lagged(_))) => {
                            break Bytes::from_static(
                                b"data: {\"event\":\"missed\",\"payload\":null}\n\n",
                            )
                        }
                        Ok(Err(RecvError::Closed)) => return None,
                    }
                };
                Some((Ok(part), (receiver, alive, None)))
            },
        );
        (
            [
                (header::CONTENT_TYPE, "text/event-stream"),
                // Asks nginx not to hold the stream back.
                (header::HeaderName::from_static("x-accel-buffering"), "no"),
            ],
            Body::from_stream(stream),
        )
            .into_response()
    }
}
