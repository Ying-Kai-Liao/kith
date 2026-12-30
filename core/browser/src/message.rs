//! The CDP envelope. `params`, `result` and `error` stay as the bytes that arrived unless routing has to look inside.

use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, value::RawValue};

#[derive(Deserialize, Serialize, Default)]
pub(crate) struct Message {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub method: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub params: Option<Box<RawValue>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<Box<RawValue>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<Box<RawValue>>,
    #[serde(rename = "sessionId", skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
}

impl Message {
    pub fn parse(bytes: &[u8]) -> Option<Self> {
        serde_json::from_slice(bytes).ok()
    }

    pub fn bytes(&self) -> Vec<u8> {
        serde_json::to_vec(self).expect("serializable")
    }

    pub fn event(method: &str, params: &Value, session: Option<String>) -> Self {
        Self {
            method: Some(method.into()),
            params: Some(raw(params)),
            session,
            ..Self::default()
        }
    }
}

pub(crate) fn raw(value: &impl Serialize) -> Box<RawValue> {
    serde_json::value::to_raw_value(value).expect("serializable")
}

/// A `params` or `result` object read as `T`. Anything that is not an object is `None`: serde would otherwise fill a
/// struct from an array, by position.
pub(crate) fn object<T: DeserializeOwned>(raw: Option<&RawValue>) -> Option<T> {
    let text = raw.map_or("{}", RawValue::get);
    if !text.trim_start().starts_with('{') {
        return None;
    }
    serde_json::from_str(text).ok()
}

/// What routing reads of a target.
#[derive(Deserialize, Clone, Default)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct TargetInfo {
    pub target_id: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub url: String,
    pub opener_id: Option<String>,
    pub opener_frame_id: Option<String>,
    pub parent_frame_id: Option<String>,
    pub browser_context_id: Option<String>,
}

impl TargetInfo {
    pub fn is_page(&self) -> bool {
        self.kind == "page"
    }

    /// Shared by every tab of a site, so no one client may hold one: a stopped holder would hang the others.
    pub fn is_shared_worker(&self) -> bool {
        self.kind == "service_worker" || self.kind == "shared_worker"
    }
}
