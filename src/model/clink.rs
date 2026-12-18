use reqwest::Url;

pub(crate) struct Connection<'a> {
    pub(crate) desktop_id: u32,
    pub(crate) endpoint: Url,
    pub(crate) host: &'a str,
    pub(crate) port: &'a str,
    pub(crate) ca: &'a str,
    pub(crate) cert: &'a str,
    pub(crate) key: &'a str,
    pub(crate) token: &'a str,
    pub(crate) account: &'a str,
}
