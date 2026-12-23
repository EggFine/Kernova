//! The connection to a server that gets a key of the user's: to a service
//! here, and to whatever else Kernova connects to with one.

pub use crate::sse::{Event, Events};
use crate::{Address, ErrorKind};
use std::io;
use std::sync::Arc;
use std::time::Duration;
use ureq::Agent;
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};

/// How long to wait for a connection.
const CONNECT: Duration = Duration::from_secs(20);
/// How long a server may take in nothing of what is sent.
const STUCK: Duration = Duration::from_secs(60);

/// The HTTP client for one server, which may send nothing for `quiet`. It
/// checks certificates as the system does, goes through the system's proxy
/// except to a server nearby, and follows no redirect, as the key would go
/// along.
///
/// The certificates and the connection are ring's, as it is what Kernova has
/// already. rustls calls it out of date for having no post-quantum key
/// exchange; every service here agrees on the usual one.
#[allow(deprecated)]
pub fn agent(address: &Address, quiet: Duration) -> Agent {
    let tls = TlsConfig::builder()
        .provider(TlsProvider::Rustls)
        .unversioned_rustls_crypto_provider(Arc::new(rustls::crypto::ring::default_provider()))
        .root_certs(RootCerts::PlatformVerifier)
        .build();
    let mut config = Agent::config_builder()
        .tls_config(tls)
        .user_agent(concat!("Kernova/", env!("CARGO_PKG_VERSION")))
        .http_status_as_error(false)
        .max_redirects(0)
        .max_redirects_will_error(false)
        .timeout_connect(Some(CONNECT))
        .timeout_per_write(Some(STUCK))
        .timeout_per_read(Some(quiet));
    if address.is_near() {
        config = config.proxy(None);
    }
    config.build().new_agent()
}

/// Why there was no answer at all.
pub fn no_answer(error: ureq::Error) -> ErrorKind {
    use ureq::Error;
    match error {
        Error::Timeout(ureq::Timeout::Connect | ureq::Timeout::Resolve) => ErrorKind::Offline,
        Error::Timeout(_) => ErrorKind::Timeout,
        Error::Rustls(rustls::Error::InvalidCertificate(_)) | Error::Tls(_) => {
            ErrorKind::Certificate
        }
        Error::Protocol(_) | Error::LargeResponseHeader(..) => ErrorKind::Garbled,
        Error::Http(_) | Error::BadUri(_) => ErrorKind::NotFound,
        Error::Io(error) => no_connection(&error),
        _ => ErrorKind::Offline,
    }
}

/// The same for an error of the connection, which carries those of the
/// certificate inside it.
fn no_connection(error: &io::Error) -> ErrorKind {
    let certificate = error
        .get_ref()
        .and_then(|inner| inner.downcast_ref::<rustls::Error>())
        .is_some_and(|inner| matches!(inner, rustls::Error::InvalidCertificate(_)));
    if certificate {
        ErrorKind::Certificate
    } else if error.kind() == io::ErrorKind::TimedOut {
        ErrorKind::Timeout
    } else {
        ErrorKind::Offline
    }
}

/// Why an answer ended before its end.
pub fn cut_off(error: io::Error) -> ErrorKind {
    let timed_out = error.kind() == io::ErrorKind::TimedOut
        || error
            .get_ref()
            .and_then(|inner| inner.downcast_ref::<ureq::Error>())
            .is_some_and(|inner| matches!(inner, ureq::Error::Timeout(_)));
    if timed_out {
        ErrorKind::Timeout
    } else if error.kind() == io::ErrorKind::InvalidData {
        ErrorKind::Garbled
    } else {
        ErrorKind::Cut
    }
}
