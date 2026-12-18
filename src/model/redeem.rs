use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Serialize, Deserialize, Default)]
pub(crate) struct History {
    pub(crate) last_attempt: Option<NaiveDate>,
    pub(crate) last_success: Option<NaiveDate>,
    pub(crate) pending: Option<Value>,
}
