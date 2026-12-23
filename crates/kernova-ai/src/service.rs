//! The services Kernova can ask, and where each one answers.

use crate::Key;
use std::fmt;
use std::net::{IpAddr, Ipv6Addr};

/// A service the user has a key to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Service {
    /// Anthropic's Messages API.
    #[default]
    Claude,
    /// OpenAI's Responses API: its newer models take tools only there.
    OpenAi,
    /// Any server with OpenAI's Chat Completions API, at an address the
    /// user gives: Ollama, LM Studio, DeepSeek and many more.
    Custom,
}

impl Service {
    pub const ALL: [Service; 3] = [Service::Claude, Service::OpenAi, Service::Custom];

    /// The name it is kept under.
    pub fn id(self) -> &'static str {
        match self {
            Service::Claude => "claude",
            Service::OpenAi => "openai",
            Service::Custom => "custom",
        }
    }

    /// The service kept under `id`, if this version has it.
    pub fn named(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|service| service.id() == id)
    }

    /// What the user sees.
    pub fn label(self) -> &'static str {
        match self {
            Service::Claude => "Claude",
            Service::OpenAi => "OpenAI",
            Service::Custom => "自定义地址",
        }
    }

    /// Who gets what is sent.
    pub fn company(self) -> &'static str {
        match self {
            Service::Claude => "Anthropic",
            Service::OpenAi => "OpenAI",
            Service::Custom => "这个地址",
        }
    }

    /// The model asked until the user picks one; none for a server whose
    /// models Kernova cannot know.
    pub fn default_model(self) -> Option<&'static str> {
        match self {
            Service::Claude => Some("claude-opus-5-6"),
            Service::OpenAi => Some("gpt-6.3-astra"),
            Service::Custom => None,
        }
    }

    /// The service's own address; none for [`Service::Custom`].
    pub fn address(self) -> Option<&'static str> {
        match self {
            Service::Claude => Some("https://api.anthropic.com/v1"),
            Service::OpenAi => Some("https://api.openai.com/v1"),
            Service::Custom => None,
        }
    }

    /// Whether it answers nobody without a key. A server of one's own often
    /// needs none.
    pub fn needs_key(self) -> bool {
        self != Service::Custom
    }
}

/// Where a request goes and as whom.
#[derive(Clone, Debug, PartialEq)]
pub struct Endpoint {
    service: Service,
    address: Address,
    key: Option<Key>,
}

impl Endpoint {
    /// One of the services with an address of its own. `None` for
    /// [`Service::Custom`], which needs [`Endpoint::custom`].
    pub fn new(service: Service, key: Key) -> Option<Self> {
        Some(Endpoint {
            service,
            address: Address(service.address()?.to_owned()),
            key: Some(key),
        })
    }

    /// A server at an address the user gave.
    pub fn custom(address: Address, key: Option<Key>) -> Self {
        Endpoint {
            service: Service::Custom,
            address,
            key,
        }
    }

    /// `service` answering at another address, for tests against a server
    /// on this computer.
    #[doc(hidden)]
    pub fn stand_in(service: Service, address: Address, key: Option<Key>) -> Self {
        Endpoint {
            service,
            address,
            key,
        }
    }

    pub fn service(&self) -> Service {
        self.service
    }

    pub fn address(&self) -> &Address {
        &self.address
    }

    pub fn key(&self) -> Option<&Key> {
        self.key.as_ref()
    }

    /// The full address of `path`, such as `/models`.
    pub(crate) fn url(&self, path: &str) -> String {
        format!("{}{path}", self.address.0)
    }
}

/// The address of a server, checked: `https://`, or `http://` only on this
/// computer or the local network, where a key does not cross the internet
/// in the clear.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Address(String);

/// Why an address is not taken.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AddressProblem {
    Empty,
    /// Not `https://` or `http://` and a host.
    NotAnAddress,
    /// `http://` to a server out on the internet.
    NotEncrypted,
    /// A name and password, a `?` or a `#` in it.
    TooMuch,
}

impl AddressProblem {
    /// What the user reads under the field.
    pub fn said(self) -> &'static str {
        match self {
            AddressProblem::Empty => "填上服务的地址，比如 http://localhost:11434/v1。",
            AddressProblem::NotAnAddress => {
                "这不像一个地址。要以 https:// 开头，本机和局域网可以用 http://。"
            }
            AddressProblem::NotEncrypted => {
                "http:// 没有加密，密钥会被路上的人看到。换成 https:// 的地址，只有本机和局域网可以用 http://。"
            }
            AddressProblem::TooMuch => "地址里不能带账号、? 或 #，密钥请填在下面。",
        }
    }
}

impl Address {
    /// An address as the user typed or pasted it. The end of a full address
    /// copied from a service's pages, such as `/chat/completions`, is left
    /// out.
    pub fn parse(text: &str) -> Result<Self, AddressProblem> {
        if text.contains('?') {
            return Err(AddressProblem::TooMuch);
        }
        let mut address = Self::parse_whole(text)?;
        address.end_before_slashes();
        for end in ["/chat/completions", "/models"] {
            if let Some(shorter) = address.0.strip_suffix(end) {
                address.0.truncate(shorter.len());
                address.end_before_slashes();
                break;
            }
        }
        Ok(address)
    }

    fn end_before_slashes(&mut self) {
        self.0.truncate(self.0.trim_end_matches('/').len());
    }

    /// The same with all that comes after the server, as one place there is
    /// meant and no API below it. It may have a `?`.
    pub fn parse_whole(text: &str) -> Result<Self, AddressProblem> {
        let text = text.trim();
        if text.is_empty() {
            return Err(AddressProblem::Empty);
        }
        let (scheme, rest) = text.split_once("://").ok_or(AddressProblem::NotAnAddress)?;
        let encrypted = match scheme.to_ascii_lowercase().as_str() {
            "https" => true,
            "http" => false,
            _ => return Err(AddressProblem::NotAnAddress),
        };
        if rest.contains(['@', '#']) {
            return Err(AddressProblem::TooMuch);
        }
        if !rest.bytes().all(|byte| byte.is_ascii_graphic()) || rest.contains('\\') {
            return Err(AddressProblem::NotAnAddress);
        }
        let (server, path) = match rest.find(['/', '?']) {
            Some(slash) => rest.split_at(slash),
            None => (rest, ""),
        };
        let host = host_of(server).ok_or(AddressProblem::NotAnAddress)?;
        if !encrypted && !is_near(&host) {
            return Err(AddressProblem::NotEncrypted);
        }
        let scheme = if encrypted { "https" } else { "http" };
        Ok(Address(format!(
            "{scheme}://{}{path}",
            server.to_ascii_lowercase()
        )))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The server alone, such as `api.example.com` or `localhost:8080`.
    pub fn server(&self) -> &str {
        let rest = self.0.split_once("://").map_or("", |(_, rest)| rest);
        rest.split(['/', '?']).next().unwrap_or(rest)
    }

    /// The same server with `/v1` after it, where most of them answer; none
    /// if the address goes on to a path already.
    pub(crate) fn with_v1(&self) -> Option<Self> {
        let server = self.0.split_once("://")?.1;
        (!server.contains('/')).then(|| Address(format!("{}/v1", self.0)))
    }

    /// Whether it is on this computer or the local network, which a proxy
    /// does not reach.
    pub fn is_near(&self) -> bool {
        host_of(self.server()).is_some_and(|host| is_near(&host))
    }
}

impl fmt::Display for Address {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// The host of `host`, `host:port` or `[v6]:port`, in lower case.
fn host_of(server: &str) -> Option<String> {
    let (host, port) = if let Some(rest) = server.strip_prefix('[') {
        let (host, after) = rest.split_once(']')?;
        host.parse::<Ipv6Addr>().ok()?;
        let port = match after {
            "" => None,
            after => Some(after.strip_prefix(':')?),
        };
        (host, port)
    } else {
        match server.split_once(':') {
            Some((host, port)) => (host, Some(port)),
            None => (server, None),
        }
    };
    if port.is_some_and(|port| port.parse::<u16>().is_err()) {
        return None;
    }
    let is_name = !host.is_empty()
        && host
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b':'));
    is_name.then(|| host.to_ascii_lowercase())
}

/// Whether `host` is this computer or one on the local network.
fn is_near(host: &str) -> bool {
    match host.parse::<IpAddr>() {
        Ok(IpAddr::V4(ip)) => ip.is_loopback() || ip.is_private() || ip.is_link_local(),
        Ok(IpAddr::V6(ip)) => {
            ip.is_loopback() || ip.is_unique_local() || ip.is_unicast_link_local()
        }
        // `localhost`, a computer's name on the local network, or its name
        // there with .local; every name on the internet has a dot.
        Err(_) => {
            // Not `127.1` or `0x7f000001`, which resolvers read as numbers.
            let is_number = host.starts_with(|c: char| c.is_ascii_digit());
            !is_number
                && (!host.contains('.') || host.ends_with(".localhost") || host.ends_with(".local"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(text: &str) -> Result<String, AddressProblem> {
        Address::parse(text).map(|address| address.0)
    }

    #[test]
    fn an_address_is_kept_as_the_server_and_its_path() {
        for (typed, kept) in [
            ("https://api.deepseek.com", "https://api.deepseek.com"),
            (" https://api.deepseek.com/ ", "https://api.deepseek.com"),
            ("HTTPS://API.Example.com/V1", "https://api.example.com/V1"),
            (
                "https://example.com/v1/chat/completions",
                "https://example.com/v1",
            ),
            ("http://localhost:11434/v1", "http://localhost:11434/v1"),
            ("http://127.0.0.1:1234/v1/", "http://127.0.0.1:1234/v1"),
            ("http://192.168.1.20:8000", "http://192.168.1.20:8000"),
            ("http://[::1]:8080/v1", "http://[::1]:8080/v1"),
            ("http://nas:8080/v1", "http://nas:8080/v1"),
            ("http://studio.local/v1", "http://studio.local/v1"),
        ] {
            assert_eq!(parsed(typed).as_deref(), Ok(kept), "{typed}");
        }
    }

    #[test]
    fn an_address_that_would_leak_the_key_is_refused() {
        for text in [
            "http://api.example.com/v1",
            "http://8.8.8.8/v1",
            "http://172.32.0.1/v1",
            "http://localhost.example.com/v1",
            "http://127.1/v1",
        ] {
            assert_eq!(parsed(text), Err(AddressProblem::NotEncrypted), "{text}");
        }
        for text in [
            "https://user:pass@example.com/v1",
            "https://example.com/v1?key=1",
            "https://example.com/v1#a",
        ] {
            assert_eq!(parsed(text), Err(AddressProblem::TooMuch), "{text}");
        }
    }

    #[test]
    fn what_is_not_an_address_is_refused() {
        assert_eq!(parsed("  "), Err(AddressProblem::Empty));
        for text in [
            "api.example.com/v1",
            "ftp://example.com",
            "https://",
            "https:///v1",
            "https://例子.com/v1",
            "https://example.com:port/v1",
            "https://exam ple.com",
        ] {
            assert_eq!(parsed(text), Err(AddressProblem::NotAnAddress), "{text}");
        }
    }

    #[test]
    fn v1_is_tried_only_after_a_bare_server() {
        let v1 = |text: &str| Address::parse(text).unwrap().with_v1().map(|it| it.0);
        assert_eq!(
            v1("http://localhost:11434").as_deref(),
            Some("http://localhost:11434/v1")
        );
        assert_eq!(v1("https://example.com/api"), None);
    }

    #[test]
    fn a_proxy_is_not_used_nearby() {
        let near = |text: &str| Address::parse(text).unwrap().is_near();
        assert!(near("http://localhost:11434/v1"));
        assert!(near("https://10.0.0.5/v1"));
        assert!(!near("https://api.deepseek.com"));
    }

    #[test]
    fn services_are_kept_by_name() {
        for service in Service::ALL {
            assert_eq!(Service::named(service.id()), Some(service));
        }
        assert_eq!(Service::named("a later one"), None);
    }
}
