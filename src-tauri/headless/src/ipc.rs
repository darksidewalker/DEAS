//! Streams the parts of one answer to its caller.
use crate::Error;
use std::marker::PhantomData;
use std::sync::Arc;

type Sink = dyn Fn(serde_json::Value) -> Result<(), Error> + Send + Sync;

pub struct Channel<T> {
    sink: Arc<Sink>,
    kind: PhantomData<fn(T)>,
}
impl<T> Clone for Channel<T> {
    fn clone(&self) -> Self {
        Self {
            sink: Arc::clone(&self.sink),
            kind: PhantomData,
        }
    }
}
impl<T: serde::Serialize> Channel<T> {
    pub fn new(
        sink: impl Fn(serde_json::Value) -> Result<(), Error> + Send + Sync + 'static,
    ) -> Self {
        Self {
            sink: Arc::new(sink),
            kind: PhantomData,
        }
    }
    pub fn send(&self, part: T) -> Result<(), Error> {
        let part = serde_json::to_value(part)
            .map_err(|_| Error("the message cannot be written as JSON"))?;
        (self.sink)(part)
    }
}
