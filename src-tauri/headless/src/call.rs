//! One command called from outside: its arguments as JSON, and its answer as JSON.
use crate::{ipc::Channel, AppHandle, Error};
use serde::{de::DeserializeOwned, Serialize};
use serde_json::{Map, Value};
use std::{future::Future, pin::Pin, sync::Arc};

/// Delivers a part of a streamed answer to the caller's channel of that name.
pub type Parts = Arc<dyn Fn(&str, Value) -> Result<(), Error> + Send + Sync>;
pub type Reply = Pin<Box<dyn Future<Output = Result<Value, Value>> + Send>>;
pub type Handler = fn(Call) -> Reply;

pub struct Call {
    pub app: AppHandle,
    pub args: Map<String, Value>,
    pub parts: Parts,
}
impl Call {
    /// A missing argument reads as null, so only optional ones may be left out.
    pub fn take<T: DeserializeOwned>(&mut self, name: &str) -> Result<T, Value> {
        serde_json::from_value(self.args.remove(name).unwrap_or(Value::Null))
            .map_err(|error| Value::String(format!("Invalid argument {name}: {error}")))
    }
    pub fn channel<T: Serialize>(&mut self, name: &str) -> Result<Channel<T>, Value> {
        let id: String = self.take(name)?;
        if id.is_empty() || id.len() > 64 {
            return Err(Value::String(format!("Invalid argument {name}")));
        }
        let parts = Arc::clone(&self.parts);
        Ok(Channel::new(move |part| parts(&id, part)))
    }
}

pub fn answer<T: Serialize, E: Serialize>(result: Result<T, E>) -> Result<Value, Value> {
    let json = |value: Result<Value, serde_json::Error>| {
        value.map_err(|_| Value::String("The answer cannot be written as JSON".into()))
    };
    match result {
        Ok(value) => json(serde_json::to_value(value)),
        Err(error) => Err(json(serde_json::to_value(error)).unwrap_or_else(|e| e)),
    }
}
