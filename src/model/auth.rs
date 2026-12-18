use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};

pub(crate) const NATIVE: Identity = Identity {
    kind: "25",
    version: "204010005",
    app: "4.1.0.656",
    name: "Windows",
    model: "windows",
    system: "Windows",
};
const BROWSER: &str = "Windows NT 10.0; Win64; x64";
pub(crate) const CLINK: Identity = Identity {
    kind: "60",
    version: "103020001",
    app: "3.2.0",
    name: "Chrome浏览器",
    model: BROWSER,
    system: BROWSER,
};

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Identity {
    pub(crate) kind: &'static str,
    pub(crate) version: &'static str,
    pub(crate) app: &'static str,
    pub(crate) name: &'static str,
    pub(crate) model: &'static str,
    pub(crate) system: &'static str,
}

impl Identity {
    pub(crate) fn form(self, code: &str) -> Vec<(&'static str, &str)> {
        vec![
            ("deviceCode", code),
            ("deviceName", self.name),
            ("deviceType", self.kind),
            ("deviceModel", self.model),
            ("appVersion", self.app),
            ("sysVersion", self.system),
            ("clientVersion", self.version),
        ]
    }
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Profile {
    pub(crate) user_id: i64,
    pub(crate) user_eid: String,
    pub(crate) tenant_id: i64,
    pub(crate) secret_key: String,
    pub(crate) common_login_req_header: String,
    #[serde(default)]
    pub(crate) user_name: String,
    #[serde(default, skip_serializing)]
    pub(crate) mobilephone: String,
    #[serde(default)]
    pub(crate) bonded_device: bool,
    #[serde(default)]
    pub(crate) offset_time: i64,
    #[serde(default, skip_serializing)]
    pub(crate) timestamp: i64,
}

impl Profile {
    pub(crate) fn validate(&self) -> Result<()> {
        ensure!(
            self.user_id > 0
                && self.tenant_id > 0
                && !self.user_eid.is_empty()
                && !self.secret_key.is_empty()
                && !self.common_login_req_header.is_empty(),
            "鉴权字段不完整"
        );
        Ok(())
    }
}
