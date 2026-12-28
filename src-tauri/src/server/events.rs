//! Live updates to the browser as server-sent events.
//!
//! Proxies cut a connection after a while and the browser opens a new one. It then names the last
//! event it got, and the ones it missed are sent again.
use super::{http::Page, login::Key};
use axum::{
    body::{Body, Bytes},
    http::header,
    response::{IntoResponse, Response},
};
use serde_json::{json, Value};
use std::{
    collections::VecDeque,
    convert::Infallible,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::sync::broadcast::{channel, error::RecvError, Receiver, Sender};

/// Kept for a page that comes back; a chat answer has a part for every few letters.
const KEPT: usize = 4096;
/// Also how soon an open stream notices that its session ended.
const PULSE: Duration = Duration::from_secs(15);

struct Event {
    number: u64,
    /// Only for this page of this session; none is for all.
    to: Option<(Key, Page)>,
    text: Bytes,
}
impl Event {
    fn is_for(&self, own: &(Key, Page)) -> bool {
        self.to.as_ref().is_none_or(|to| to == own)
    }
}
struct Past {
    next: u64,
    events: VecDeque<Arc<Event>>,
}
#[derive(Clone)]
pub struct Events {
    live: Sender<Arc<Event>>,
    past: Arc<Mutex<Past>>,
    /// Numbers of an earlier run mean nothing.
    run: Arc<str>,
}

impl Events {
    pub fn new() -> Self {
        Self {
            live: channel(KEPT).0,
            past: Arc::new(Mutex::new(Past {
                next: 1,
                events: VecDeque::new(),
            })),
            run: uuid::Uuid::new_v4().simple().to_string().into(),
        }
    }
    pub fn send_all(&self, name: &str, payload: &Value) {
        self.send(None, name, payload);
    }
    pub fn send_one(&self, session: Key, page: &Page, name: &str, payload: &Value) {
        self.send(Some((session, page.clone())), name, payload);
    }
    fn send(&self, to: Option<(Key, Page)>, name: &str, payload: &Value) {
        let mut past = self.past.lock().unwrap_or_else(|e| e.into_inner());
        let number = past.next;
        past.next += 1;
        // JSON has no raw line breaks, so one data line is enough.
        let text = json!({ "event": name, "payload": payload }).to_string();
        let event = Arc::new(Event {
            number,
            to,
            text: format!("id: {}-{number}\ndata: {text}\n\n", self.run).into(),
        });
        past.events.push_back(Arc::clone(&event));
        if past.events.len() > KEPT {
            past.events.pop_front();
        }
        // Under the same lock, so that everybody gets them in this order.
        let _ = self.live.send(event);
    }

    /// Subscribes and collects what came after `last`; the flag tells that some of it is gone.
    fn resume(
        &self,
        last: Option<&str>,
        own: &(Key, Page),
    ) -> (Receiver<Arc<Event>>, Vec<Bytes>, bool) {
        let past = self.past.lock().unwrap_or_else(|e| e.into_inner());
        let live = self.live.subscribe();
        let Some(last) = last else {
            return (live, Vec::new(), false);
        };
        let number = last
            .strip_prefix(&*self.run)
            .and_then(|rest| rest.strip_prefix('-')?.parse::<u64>().ok());
        let Some(number) = number else {
            return (live, Vec::new(), true);
        };
        let oldest = past.events.front().map_or(past.next, |event| event.number);
        let texts = past
            .events
            .iter()
            .filter(|event| event.number > number && event.is_for(own))
            .map(|event| event.text.clone())
            .collect();
        (live, texts, number + 1 < oldest)
    }

    /// Starts with `ready`. `missed` tells the page that something is gone for good.
    pub fn stream(
        &self,
        key: Key,
        page: Page,
        last: Option<&str>,
        alive: impl Fn() -> bool + Send + 'static,
    ) -> Response {
        const MISSED: &[u8] = b"data: {\"event\":\"missed\",\"payload\":null}\n\n";
        let own = (key, page);
        let (receiver, texts, gap) = self.resume(last, &own);
        let mut start = Vec::new();
        for text in texts {
            start.extend_from_slice(&text);
        }
        if gap {
            start.extend_from_slice(MISSED);
        }
        start.extend_from_slice(b"data: {\"event\":\"ready\",\"payload\":null}\n\n");
        let stream = futures_util::stream::unfold(
            (receiver, alive, Some(Bytes::from(start)), own),
            |(mut receiver, alive, mut start, own)| async move {
                if let Some(start) = start.take() {
                    return Some((Ok::<_, Infallible>(start), (receiver, alive, None, own)));
                }
                let pulse = tokio::time::Instant::now() + PULSE;
                let part = loop {
                    let next = tokio::time::timeout_at(pulse, receiver.recv()).await;
                    if !alive() {
                        return None;
                    }
                    match next {
                        Err(_) => break Bytes::from_static(b": pulse\n\n"),
                        Ok(Ok(event)) if event.is_for(&own) => break event.text.clone(),
                        Ok(Ok(_)) => {}
                        Ok(Err(RecvError::Lagged(_))) => break Bytes::from_static(MISSED),
                        Ok(Err(RecvError::Closed)) => return None,
                    }
                };
                Some((Ok(part), (receiver, alive, None, own)))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_that_comes_back_gets_what_it_missed_and_nothing_else() {
        let events = Events::new();
        let (mine, other) = (([1; 32], Page("a".into())), ([2; 32], Page("a".into())));
        for part in 1..=4 {
            events.send_one(mine.0, &mine.1, "channel", &json!(part));
            events.send_one(other.0, &other.1, "channel", &json!("secret"));
        }
        let id = |number: u64| format!("{}-{number}", events.run);
        let texts = |last: &str| {
            let (_, texts, gap) = events.resume(Some(last), &mine);
            let text: String = texts
                .iter()
                .map(|text| String::from_utf8_lossy(text).into_owned())
                .collect();
            (text, gap)
        };
        // Its second part was number 3.
        let (text, gap) = texts(&id(3));
        assert!(!gap && !text.contains("secret"));
        assert!(text.contains("\"payload\":3") && text.contains("\"payload\":4"));
        assert!(!text.contains("\"payload\":2"));
        assert_eq!(texts(&id(8)), (String::new(), false));
        // An earlier run of the server, or nonsense.
        for bad in ["other-3", "3", ""] {
            assert_eq!(texts(bad), (String::new(), true), "{bad}");
        }
        assert!(!events.resume(None, &mine).2);
        for _ in 0..KEPT {
            events.send_all("progress", &json!(0));
        }
        assert!(texts(&id(3)).1, "what is gone is said to be gone");
        assert!(events.past.lock().unwrap().events.len() <= KEPT);
    }
}
