//! Why a server cannot be used, in words the user can act on.

use crate::words;
use kernova_ai::{ErrorKind, Key};

/// The most kept of what a server said about it.
const MAX_DETAIL: usize = 600;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProblemKind {
    /// There is no program of that name on this computer.
    NoProgram,
    /// It is there and does not start.
    NotStarted,
    /// It cannot be given these words, as a batch file on Windows would
    /// take them for orders.
    BadWords,
    /// The program ended by itself.
    Ended,
    /// No connection.
    Offline,
    /// The server's certificate is not one this computer trusts.
    Certificate,
    /// The server sent the request on to another address.
    Redirected,
    /// Nothing at the address speaks MCP.
    NotThere,
    /// It wants a key, or does not know the one it got.
    NeedsKey,
    /// The key may not do this.
    NotAllowed,
    /// Too many requests, or the server is broken for now.
    Busy,
    /// Nothing came for too long.
    Timeout,
    /// The connection ended in the middle of an answer.
    Cut,
    /// What it answers is not MCP.
    Garbled,
    /// It speaks no version of MCP that Kernova does.
    Version,
    /// It wants to ask the user or the model something, which Kernova lets
    /// no server do.
    AsksBack,
    /// It refused the request.
    Refused,
    /// The user stopped it.
    Stopped,
}

/// What went wrong, and what the server or program itself said about it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    pub kind: ProblemKind,
    pub detail: Option<String>,
}

impl From<ProblemKind> for Problem {
    fn from(kind: ProblemKind) -> Self {
        Problem { kind, detail: None }
    }
}

impl From<ErrorKind> for Problem {
    fn from(kind: ErrorKind) -> Self {
        let kind = match kind {
            ErrorKind::Certificate => ProblemKind::Certificate,
            ErrorKind::Timeout => ProblemKind::Timeout,
            ErrorKind::Cut => ProblemKind::Cut,
            ErrorKind::Garbled => ProblemKind::Garbled,
            ErrorKind::NotFound => ProblemKind::NotThere,
            _ => ProblemKind::Offline,
        };
        kind.into()
    }
}

impl Problem {
    /// With what was said about it, cleaned and without the user's keys.
    pub(crate) fn saying(mut self, said: &str, keys: &[Key]) -> Self {
        let said = keys
            .iter()
            .fold(said.to_owned(), |said, key| key.scrub(&said));
        let (said, is_cut) = words::cut(words::clean(&said).trim().to_owned(), MAX_DETAIL);
        self.detail = match is_cut {
            true => Some(said + "…"),
            false => Some(said).filter(|said| !said.is_empty()),
        };
        self
    }

    /// What the user reads: what happened and what to do about it.
    pub fn said(&self) -> &'static str {
        match self.kind {
            ProblemKind::NoProgram => {
                "这台电脑上找不到这个命令。检查一下有没有写错，或者先把它装上。"
            }
            ProblemKind::NotStarted => "这个程序启动不了。",
            ProblemKind::BadWords => {
                "参数里有 Windows 批处理会当成命令的字符，不能这样启动。换一种写法。"
            }
            ProblemKind::Ended => "这个程序自己退出了。",
            ProblemKind::Offline => "连不上这个地址。检查一下网络和地址。",
            ProblemKind::Certificate => "这个网站的证书有问题，Kernova 没有连。",
            ProblemKind::Redirected => {
                "服务器要转到另一个地址。Kernova 不跟过去，免得密钥一起过去。请填最后的那个地址。"
            }
            ProblemKind::NotThere => {
                "这个地址上没有 MCP 服务，或者它用的是已经淘汰的接法（SSE）。看看它的说明里有没有新的地址。"
            }
            ProblemKind::NeedsKey => "它要密钥，或者不认现在这个。检查一下有没有贴全。",
            ProblemKind::NotAllowed => "这个密钥没有权限这样用。",
            ProblemKind::Busy => "它现在忙不过来，过一会儿再试。",
            ProblemKind::Timeout => "等了很久没有回音。",
            ProblemKind::Cut => "连接中断了，没有收全。",
            ProblemKind::Garbled => "它回的不是 MCP 的内容。检查一下地址或命令。",
            ProblemKind::Version => "它用的 MCP 版本和 Kernova 的对不上。更新一下它再试。",
            ProblemKind::AsksBack => "它要反过来问你或者问 AI，Kernova 还不支持这样用。",
            ProblemKind::Refused => "它没接受这次请求。",
            ProblemKind::Stopped => "已停止。",
        }
    }

    /// What the model reads.
    pub fn told(&self) -> String {
        let told = match self.kind {
            ProblemKind::NoProgram
            | ProblemKind::NotStarted
            | ProblemKind::BadWords
            | ProblemKind::Ended => "The server is a program that is not running.",
            ProblemKind::Offline
            | ProblemKind::Certificate
            | ProblemKind::Redirected
            | ProblemKind::NotThere => "The server cannot be reached.",
            ProblemKind::NeedsKey | ProblemKind::NotAllowed => {
                "The server does not take the user's key."
            }
            ProblemKind::Busy => "The server is busy.",
            ProblemKind::Timeout => "The server did not answer in time.",
            ProblemKind::Cut => {
                "The connection broke before the answer was whole, so it may or may not have done it."
            }
            ProblemKind::Garbled | ProblemKind::Version => {
                "The server's answer could not be understood."
            }
            ProblemKind::AsksBack => {
                "The server wants to ask something back, which Kernova does not let it."
            }
            ProblemKind::Refused => "The server refused the call.",
            ProblemKind::Stopped => "The user stopped it.",
        };
        match &self.detail {
            Some(detail) => format!("{told} It said: {detail}"),
            None => told.to_owned(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_server_said_goes_without_the_key() {
        let key = Key::parse("ghp_0123456789abcdef").unwrap();
        let problem = Problem::from(ProblemKind::NeedsKey)
            .saying("Bad token\u{200b} ghp_0123456789abcdef\n", &[key]);
        assert_eq!(problem.detail.as_deref(), Some("Bad token （密钥）"));
        assert!(!problem.told().contains("ghp_"));
        let long = Problem::from(ProblemKind::Refused).saying(&"长".repeat(5000), &[]);
        assert_eq!(long.detail.unwrap().chars().count(), MAX_DETAIL + 1);
    }
}
