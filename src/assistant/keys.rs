//! Where the user's keys are: in the system's credential store (Windows'
//! Credential Manager, macOS's Keychain, the Secret Service on Linux), read
//! once and held in memory while Kernova runs. When the system has no such
//! store, as some Linux desktops, a key lasts for this run only and the form
//! says so; it is never written to a file instead.

use super::prefs;
use gpui_kit::{App, AsyncApp, BorrowAppContext as _, Global, Task};
use kernova_ai::{Address, Key, Service};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

/// A key and the address it was given for, which only a server of one's own
/// has: a key goes to no other address than the one it was typed in for.
#[derive(Clone, Debug, PartialEq)]
struct Held {
    key: Key,
    address: String,
}

/// What is known of a service's key.
#[derive(Clone, Debug, Default, PartialEq)]
enum Known {
    /// The store has not answered yet.
    #[default]
    NotRead,
    None,
    /// On its way into the store.
    Keeping(Held),
    /// In the system's store.
    Kept(Held),
    /// In memory only, since the store would not have it.
    ThisRun(Held),
}

/// The keys, one a service.
pub(crate) struct Keys {
    store: Store,
    known: HashMap<Service, Known>,
    read: bool,
}

impl Global for Keys {}

/// What a store holds under a name: an account and the secret.
type Entry = (String, Vec<u8>);
type Entries = Rc<RefCell<HashMap<String, Entry>>>;

/// Where they are kept.
#[derive(Clone)]
enum Store {
    System,
    /// For tests: in memory, or, with nothing, a system without a store.
    #[cfg_attr(not(test), allow(dead_code))]
    Memory(Option<Entries>),
}

impl Keys {
    /// The system's credential store.
    pub(crate) fn of_system() -> Self {
        Self::at(Store::System)
    }

    /// Kept in memory, for tests.
    #[cfg(test)]
    pub(crate) fn in_memory() -> (Self, Entries) {
        let entries = Entries::default();
        (Self::at(Store::Memory(Some(entries.clone()))), entries)
    }

    /// As on a system without a credential store, for tests.
    #[cfg(test)]
    pub(crate) fn without_store() -> Self {
        Self::at(Store::Memory(None))
    }

    fn at(store: Store) -> Self {
        Keys {
            store,
            known: HashMap::new(),
            read: false,
        }
    }
}

/// The name a key is kept under.
fn name_of(service: Service) -> String {
    format!("kernova://ai/{}", service.id())
}

/// What the store is called on this system.
pub(super) fn store_label() -> &'static str {
    if cfg!(windows) {
        "Windows 凭据管理器"
    } else if cfg!(target_os = "macos") {
        "macOS 钥匙串"
    } else {
        "系统密钥环"
    }
}

impl Store {
    fn read(&self, name: &str, cx: &App) -> Task<anyhow::Result<Option<Entry>>> {
        match self {
            Store::System => cx.read_credentials(name),
            Store::Memory(Some(entries)) => Task::ready(Ok(entries.borrow().get(name).cloned())),
            Store::Memory(None) => Task::ready(Err(anyhow::anyhow!("no store"))),
        }
    }

    fn write(&self, name: &str, held: &Held, cx: &App) -> Task<anyhow::Result<()>> {
        let secret = held.key.expose().as_bytes();
        // Every store wants an account; the address is one for a server of
        // one's own, and says there what the key is for.
        let account = match held.address.as_str() {
            "" => "Kernova",
            address => address,
        };
        match self {
            Store::System => cx.write_credentials(name, account, secret),
            Store::Memory(Some(entries)) => {
                let entry = (account.to_owned(), secret.to_vec());
                entries.borrow_mut().insert(name.to_owned(), entry);
                Task::ready(Ok(()))
            }
            Store::Memory(None) => Task::ready(Err(anyhow::anyhow!("no store"))),
        }
    }

    fn delete(&self, name: &str, cx: &App) -> Task<anyhow::Result<()>> {
        match self {
            Store::System => cx.delete_credentials(name),
            Store::Memory(Some(entries)) => {
                let entry = entries.borrow_mut().remove(name);
                Task::ready(
                    entry
                        .map(|_| ())
                        .ok_or_else(|| anyhow::anyhow!("not there")),
                )
            }
            Store::Memory(None) => Task::ready(Err(anyhow::anyhow!("no store"))),
        }
    }
}

/// What an entry of the store holds.
fn held(service: Service, entry: Option<Entry>) -> Option<Held> {
    let (account, secret) = entry?;
    let key = Key::parse(std::str::from_utf8(&secret).ok()?)?;
    let address = match service {
        Service::Custom => account,
        _ => String::new(),
    };
    Some(Held { key, address })
}

fn known(service: Service, cx: &App) -> Known {
    cx.try_global::<Keys>()
        .and_then(|keys| keys.known.get(&service).cloned())
        .unwrap_or_default()
}

fn set_known(service: Service, known: Known, cx: &mut App) {
    if cx.has_global::<Keys>() {
        cx.update_global::<Keys, _>(|keys, _| keys.known.insert(service, known));
        cx.refresh_windows();
    }
}

/// Reads the keys, the first time something needs them. Not at start: a
/// locked store asks the user to unlock it, which nobody expects who only
/// opened a document.
pub(super) fn read(cx: &mut App) {
    let Some(keys) = cx.try_global::<Keys>().filter(|keys| !keys.read) else {
        return;
    };
    let store = keys.store.clone();
    cx.global_mut::<Keys>().read = true;
    for service in Service::ALL {
        let reading = store.read(&name_of(service), cx);
        cx.spawn(async move |cx: &mut AsyncApp| {
            let entry = reading.await.unwrap_or_else(|error| {
                log::warn!("could not read the key of {}: {error}", service.id());
                None
            });
            cx.update(|cx| {
                // One typed in while the store was thinking is newer.
                if known(service, cx) == Known::NotRead {
                    let found = held(service, entry).map_or(Known::None, Known::Kept);
                    set_known(service, found, cx);
                }
            });
        })
        .detach();
    }
}

/// Whether the store is still to answer.
pub(super) fn reading(service: Service, cx: &App) -> bool {
    cx.has_global::<Keys>() && known(service, cx) == Known::NotRead
}

/// The key to ask `service` with; for a server of one's own only the one
/// given for the address it has now.
pub(super) fn key(service: Service, cx: &App) -> Option<Key> {
    let (Known::Keeping(held) | Known::Kept(held) | Known::ThisRun(held)) = known(service, cx)
    else {
        return None;
    };
    let fits = service != Service::Custom
        || prefs::current(cx)
            .address()
            .is_some_and(|address| address.as_str() == held.address);
    fits.then_some(held.key)
}

/// Whether the key lasts for this run only.
pub(super) fn only_this_run(service: Service, cx: &App) -> bool {
    matches!(known(service, cx), Known::ThisRun(_))
}

/// Keeps `key`, given for `address` with a server of one's own.
pub(super) fn keep(
    service: Service,
    key: Key,
    address: Option<&Address>,
    cx: &mut App,
) -> Task<()> {
    let held = Held {
        key,
        address: address.map_or_else(String::new, |address| address.as_str().to_owned()),
    };
    let Some(store) = cx.try_global::<Keys>().map(|keys| keys.store.clone()) else {
        return Task::ready(());
    };
    // It works from now on, whatever the store says.
    set_known(service, Known::Keeping(held.clone()), cx);
    let writing = store.write(&name_of(service), &held, cx);
    cx.spawn(async move |cx: &mut AsyncApp| {
        let written = writing.await;
        if let Err(error) = &written {
            let error = held.key.scrub(&error.to_string());
            log::warn!("could not keep the key of {}: {error}", service.id());
        }
        cx.update(|cx| {
            // Unless it was taken away or changed again meanwhile.
            if known(service, cx) == Known::Keeping(held.clone()) {
                let now = match written {
                    Ok(()) => Known::Kept(held),
                    Err(_) => Known::ThisRun(held),
                };
                set_known(service, now, cx);
            }
        });
    })
}

/// Takes the key away, from memory and from the store. False if the store
/// still has it.
pub(super) fn forget(service: Service, cx: &mut App) -> Task<bool> {
    let Some(store) = cx.try_global::<Keys>().map(|keys| keys.store.clone()) else {
        return Task::ready(true);
    };
    set_known(service, Known::None, cx);
    let deleting = store.delete(&name_of(service), cx);
    cx.spawn(async move |cx: &mut AsyncApp| {
        if deleting.await.is_ok() {
            return true;
        }
        // Every store calls it an error when there was nothing to take away.
        let still = cx.update(|cx| store.read(&name_of(service), cx)).await;
        !matches!(still, Ok(Some(_)))
    })
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::rc::Rc;

    /// The real one: Windows' Credential Manager keeps a key, gives it back
    /// and lets go of it. Under a name of the test's own, and only here, as
    /// CI's other systems have no store without a desktop.
    #[test]
    fn windows_keeps_a_key_and_lets_go_of_it() {
        let name = format!("kernova://ai/test-{}", std::process::id());
        let done = Rc::new(RefCell::new(Vec::new()));
        let seen = done.clone();
        gpui_kit::application().run(move |cx| {
            cx.spawn(async move |cx: &mut AsyncApp| {
                let key = Key::parse("sk-test-0123456789abcdef").expect("a key");
                let held = Held {
                    key,
                    address: "http://localhost:11434/v1".into(),
                };
                let store = Store::System;
                let read = |cx: &mut AsyncApp| cx.update(|cx| store.read(&name, cx));
                let written = cx.update(|cx| store.write(&name, &held, cx)).await;
                let there = read(cx).await;
                let deleted = cx.update(|cx| store.delete(&name, cx)).await;
                let gone = read(cx).await;
                seen.borrow_mut().extend([
                    ("written", written.is_ok()),
                    (
                        "there",
                        there.is_ok_and(|entry| super::held(Service::Custom, entry) == Some(held)),
                    ),
                    ("deleted", deleted.is_ok()),
                    ("gone", matches!(gone, Ok(None))),
                ]);
                cx.update(|cx| cx.quit());
            })
            .detach();
        });
        assert_eq!(
            *done.borrow(),
            ["written", "there", "deleted", "gone"].map(|step| (step, true))
        );
    }
}
