//! What went wrong asking a service, in words the user can act on.

use crate::{Key, Service};
use serde_json::Value;

/// How much of what a service said about an error is kept.
const MAX_DETAIL: usize = 400;

/// The longest a service may ask Kernova to wait before it stops waiting by
/// itself and says so.
pub(crate) const LONGEST_WAIT: u64 = 20;

/// Why there is no answer, or only part of one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorKind {
    /// No key is kept for the service.
    NoKey,
    /// The service does not know the key.
    BadKey,
    /// The key may not do this: a model or a region it has no access to.
    NotAllowed,
    /// The account has no credit left.
    NoCredit,
    /// The model, or the address, is not there.
    NotFound,
    /// More was sent than the service takes.
    TooLong,
    /// The service refused the request as it stands.
    BadRequest,
    /// Too many requests; wait.
    Limited,
    /// The service is overloaded or broken for now.
    Busy,
    /// No connection to the service.
    Offline,
    /// The service's certificate is not one this computer trusts.
    Certificate,
    /// Connected, and then nothing came for too long.
    Timeout,
    /// The connection ended in the middle of an answer.
    Cut,
    /// The server sent the request on to another address, which Kernova
    /// does not follow, as the key would go with it.
    Redirected,
    /// An answer that is not one of this kind of service.
    Garbled,
}

/// What went wrong, and what the service itself said about it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AiError {
    pub kind: ErrorKind,
    /// The service's own words, with the key taken out.
    pub detail: Option<String>,
    /// How many seconds the service asked to wait.
    pub retry_after: Option<u64>,
}

impl From<ErrorKind> for AiError {
    fn from(kind: ErrorKind) -> Self {
        AiError {
            kind,
            detail: None,
            retry_after: None,
        }
    }
}

impl AiError {
    /// What an answer of `status` with `body` says went wrong.
    pub(crate) fn from_answer(
        status: u16,
        retry_after: Option<u64>,
        body: &[u8],
        key: Option<&Key>,
    ) -> Self {
        let json: Value = serde_json::from_slice(body).unwrap_or(Value::Null);
        let (code, message) = code_and_message(&json);
        let kind = match (status, code.as_deref()) {
            (_, Some("insufficient_quota" | "billing_error")) | (402, _) => ErrorKind::NoCredit,
            (_, Some("context_length_exceeded")) | (413, _) => ErrorKind::TooLong,
            (401, _) => ErrorKind::BadKey,
            (403, _) => ErrorKind::NotAllowed,
            (404, _) => ErrorKind::NotFound,
            (429, _) => ErrorKind::Limited,
            (408 | 504, _) => ErrorKind::Timeout,
            (300..=399, _) => ErrorKind::Redirected,
            (400..=499, _) => ErrorKind::BadRequest,
            (500..=599, _) => ErrorKind::Busy,
            _ => ErrorKind::Garbled,
        };
        AiError {
            kind,
            detail: message.and_then(|message| tidy(&message, key)),
            retry_after,
        }
    }

    /// What an error inside a stream, or a failed response, says.
    pub(crate) fn from_event(error: &Value, key: Option<&Key>) -> Self {
        let (code, message) = code_and_message(error);
        let kind = match code.as_deref() {
            Some("authentication_error" | "invalid_api_key") => ErrorKind::BadKey,
            Some("permission_error") => ErrorKind::NotAllowed,
            Some("billing_error" | "insufficient_quota") => ErrorKind::NoCredit,
            Some("not_found_error" | "model_not_found") => ErrorKind::NotFound,
            Some("request_too_large" | "context_length_exceeded") => ErrorKind::TooLong,
            Some("rate_limit_error" | "rate_limit_exceeded") => ErrorKind::Limited,
            Some("timeout_error") => ErrorKind::Timeout,
            Some("invalid_request_error") => ErrorKind::BadRequest,
            _ => ErrorKind::Busy,
        };
        AiError {
            kind,
            detail: message.and_then(|message| tidy(&message, key)),
            retry_after: None,
        }
    }

    /// Whether asking the same again soon may well work.
    pub fn may_pass(&self) -> bool {
        matches!(self.kind, ErrorKind::Limited | ErrorKind::Busy)
            && self.retry_after.is_none_or(|wait| wait <= LONGEST_WAIT)
    }

    /// What the user reads: what happened and what to do about it.
    pub fn said(&self, service: Service) -> String {
        // A Latin name has a space on each side of it in a Chinese line.
        let (gap, name) = match service {
            Service::Custom => ("", "这个服务".to_owned()),
            other => (" ", format!("{} ", other.label())),
        };
        let (company, label) = (service.company(), service.label());
        match self.kind {
            ErrorKind::NoKey => format!("还没有填{gap}{name}的密钥。"),
            ErrorKind::BadKey => format!("{name}不认这个密钥。检查一下有没有贴全，或者换一个。"),
            ErrorKind::NotAllowed => {
                format!("这个密钥没有权限这样用。换一个模型，或者到 {company} 的网站看看账号。")
            }
            ErrorKind::NoCredit => {
                format!("{name}的账号没有余额了。充值以后再试。")
            }
            ErrorKind::NotFound => match service {
                Service::Custom => "没找到这个模型，或者地址不对。检查一下地址和模型名。".into(),
                _ => format!("{name}没有这个模型，或者你的账号用不了它。换一个模型试试。"),
            },
            ErrorKind::TooLong => {
                "这次带的内容太长了。只选中要处理的部分，或者开一个新对话。".into()
            }
            ErrorKind::BadRequest => format!("{name}没接受这次请求。"),
            ErrorKind::Limited => match self.retry_after {
                Some(wait) if wait < 120 => format!("问得太快了，{name}要等 {wait} 秒。"),
                Some(wait) => format!(
                    "用到{gap}{name}的上限了，约 {} 分钟后再试。",
                    wait.div_ceil(60)
                ),
                None => format!("问得太快，或者用到{gap}{name}的上限了。过一会儿再试。"),
            },
            ErrorKind::Busy => format!("{name}现在忙不过来，过一会儿再试。"),
            ErrorKind::Offline => match service {
                Service::Custom => "连不上这个地址。看看服务开着没有，地址和端口对不对。".into(),
                _ => format!("连不上 {label}。检查一下网络，或者代理设置。"),
            },
            ErrorKind::Certificate => {
                format!("{name}的证书这台电脑不信任，为了不泄露密钥，没有发送。")
            }
            ErrorKind::Timeout => format!("等了很久，{name}没有回答。再试一次。"),
            ErrorKind::Cut => "回答到一半，连接断了。".into(),
            ErrorKind::Redirected => {
                "这个地址转到了别处。为了不把密钥带过去，Kernova 没有跟着走。请填最终的地址。"
                    .into()
            }
            ErrorKind::Garbled => match service {
                Service::Custom => {
                    "这个地址的回答看不懂。它要支持 OpenAI 的 Chat Completions 接口。".into()
                }
                _ => format!("{name}的回答看不懂。再试一次。"),
            },
        }
    }
}

/// The code and the message of an error, in any of the shapes services use:
/// `{"error": {"type" or "code", "message"}}`, the same without `error`
/// around it, or `{"error": "…"}`.
fn code_and_message(json: &Value) -> (Option<String>, Option<String>) {
    let error = json
        .get("error")
        .filter(|error| !error.is_null())
        .unwrap_or(json);
    if let Some(message) = error.as_str() {
        return (None, Some(message.to_owned()));
    }
    let text = |field: &str| {
        error
            .get(field)
            .and_then(Value::as_str)
            .filter(|text| !text.is_empty())
            .map(str::to_owned)
    };
    // OpenAI's `code` says more than its `type`; Claude has only a type.
    (text("code").or_else(|| text("type")), text("message"))
}

/// One line of at most [`MAX_DETAIL`] characters, without the key.
fn tidy(text: &str, key: Option<&Key>) -> Option<String> {
    let text = key.map_or_else(|| text.to_owned(), |key| key.scrub(text));
    let mut line = String::new();
    for word in text.split_whitespace() {
        if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(word);
    }
    if line.chars().count() > MAX_DETAIL {
        line = line.chars().take(MAX_DETAIL).chain(['…']).collect();
    }
    (!line.is_empty()).then_some(line)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answered(status: u16, body: &str) -> AiError {
        AiError::from_answer(status, None, body.as_bytes(), None)
    }

    #[test]
    fn errors_are_told_apart_in_every_shape() {
        let claude = answered(
            401,
            r#"{"type":"error","error":{"type":"authentication_error","message":"invalid x-api-key"}}"#,
        );
        assert_eq!(claude.kind, ErrorKind::BadKey);
        assert_eq!(claude.detail.as_deref(), Some("invalid x-api-key"));

        let openai = answered(
            429,
            r#"{"error":{"message":"You exceeded your current quota","type":"insufficient_quota","code":"insufficient_quota"}}"#,
        );
        assert_eq!(openai.kind, ErrorKind::NoCredit);
        assert_eq!(answered(429, "{}").kind, ErrorKind::Limited);

        let ollama = answered(404, r#"{"error":"model 'x' not found"}"#);
        assert_eq!(ollama.kind, ErrorKind::NotFound);
        assert_eq!(ollama.detail.as_deref(), Some("model 'x' not found"));

        assert_eq!(answered(529, "<html>").kind, ErrorKind::Busy);
        assert_eq!(answered(302, "").kind, ErrorKind::Redirected);
        assert_eq!(answered(400, "").kind, ErrorKind::BadRequest);
    }

    #[test]
    fn the_key_is_not_in_what_is_shown() {
        let key = Key::parse("sk-secret-42").unwrap();
        let error = AiError::from_answer(
            401,
            None,
            br#"{"error":{"message":"Incorrect API key\nprovided: sk-secret-42"}}"#,
            Some(&key),
        );
        assert_eq!(
            error.detail.as_deref(),
            Some("Incorrect API key provided: （密钥）")
        );
        for service in Service::ALL {
            assert!(!format!("{error:?}{}", error.said(service)).contains("secret"));
        }
    }

    #[test]
    fn only_a_short_wait_is_tried_again() {
        let limited = |retry_after| AiError {
            retry_after,
            ..ErrorKind::Limited.into()
        };
        assert!(limited(None).may_pass());
        assert!(limited(Some(5)).may_pass());
        assert!(!limited(Some(3600)).may_pass());
        assert!(!AiError::from(ErrorKind::BadKey).may_pass());
        assert_eq!(
            limited(Some(3600)).said(Service::Claude),
            "用到 Claude 的上限了，约 60 分钟后再试。"
        );
    }

    #[test]
    fn a_long_error_is_cut() {
        let error = answered(400, &format!(r#"{{"error":"{}"}}"#, "长".repeat(5000)));
        assert_eq!(error.detail.unwrap().chars().count(), MAX_DETAIL + 1);
    }
}
