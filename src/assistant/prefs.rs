//! What is kept of the assistant in `state.json`: the service, its models,
//! the address of a server of one's own, and the servers whose tools it may
//! use. Never a key, nor anything said to a model.

use super::outside::server::OutsideServer;
use crate::state;
use gpui_kit::App;
use kernova_ai::{Address, Model, Service};
use serde::{Deserialize, Serialize};

/// The most models kept of a service's list. Some servers have thousands.
const MAX_MODELS: usize = 500;

/// The assistant's choices, each by the name it is stored under.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AiPrefs {
    /// [`Service::id`]. One this version does not have is as none chosen.
    service: String,
    claude: ServicePrefs,
    openai: ServicePrefs,
    custom: ServicePrefs,
    /// The address of [`Service::Custom`].
    address: String,
    /// Whether the models at that address are given tools to change the
    /// document with; those that cannot take tools answer with an error.
    custom_edits: bool,
    /// The servers whose tools it may use, as the user allows.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    outside: Vec<OutsideServer>,
    /// How wide the sidebar was left, in logical pixels.
    #[serde(skip_serializing_if = "Option::is_none")]
    width: Option<f32>,
}

/// One service's.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct ServicePrefs {
    /// The model chosen; empty until one is.
    model: String,
    /// The models it had when it was last asked.
    models: Vec<KnownModel>,
}

/// A model as kept.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct KnownModel {
    id: String,
    name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    longest: Option<u64>,
}

impl Default for AiPrefs {
    fn default() -> Self {
        AiPrefs {
            service: Service::default().id().to_owned(),
            claude: ServicePrefs::default(),
            openai: ServicePrefs::default(),
            custom: ServicePrefs::default(),
            address: String::new(),
            custom_edits: true,
            outside: Vec::new(),
            width: None,
        }
    }
}

impl AiPrefs {
    pub(super) fn service(&self) -> Service {
        Service::named(&self.service).unwrap_or_default()
    }

    pub(super) fn choose_service(&mut self, service: Service) {
        self.service = service.id().to_owned();
    }

    fn of(&self, service: Service) -> &ServicePrefs {
        match service {
            Service::Claude => &self.claude,
            Service::OpenAi => &self.openai,
            Service::Custom => &self.custom,
        }
    }

    fn of_mut(&mut self, service: Service) -> &mut ServicePrefs {
        match service {
            Service::Claude => &mut self.claude,
            Service::OpenAi => &mut self.openai,
            Service::Custom => &mut self.custom,
        }
    }

    /// The model to ask: the one chosen, or the service's usual one.
    pub(super) fn model(&self, service: Service) -> Option<&str> {
        Some(self.of(service).model.as_str())
            .filter(|model| !model.is_empty())
            .or(service.default_model())
    }

    pub(super) fn choose_model(&mut self, service: Service, model: &str) {
        self.of_mut(service).model = model.trim().to_owned();
    }

    /// The models to choose from: what each is asked by and called.
    pub(super) fn models(&self, service: Service) -> impl Iterator<Item = (&str, &str)> {
        let models = &self.of(service).models;
        models.iter().map(|model| {
            let name = Some(model.name.as_str()).filter(|name| !name.is_empty());
            (model.id.as_str(), name.unwrap_or(&model.id))
        })
    }

    /// The name to show for a model.
    pub(super) fn name_of<'a>(&'a self, service: Service, model: &'a str) -> &'a str {
        self.models(service)
            .find(|(id, _)| *id == model)
            .map_or(model, |(_, name)| name)
    }

    /// The longest answer `model` gives, where its service said.
    pub(super) fn longest(&self, service: Service, model: &str) -> Option<u64> {
        let models = &self.of(service).models;
        models.iter().find(|known| known.id == model)?.longest
    }

    /// Keeps the models a service has now. A model chosen that is not among
    /// them any more is let go of, for the usual one if that is, or else the
    /// first.
    pub(super) fn found(&mut self, service: Service, models: &[Model]) {
        let has = |id: &str| models.iter().any(|model| model.id == id);
        let model = self
            .model(service)
            .filter(|model| has(model))
            .or(service.default_model().filter(|model| has(model)))
            .or(models.first().map(|model| model.id.as_str()))
            .map(str::to_owned);
        let prefs = self.of_mut(service);
        prefs.model = model.unwrap_or_default();
        prefs.models = models
            .iter()
            .take(MAX_MODELS)
            .map(|model| KnownModel {
                id: model.id.clone(),
                name: model.name.clone(),
                longest: model.longest,
            })
            .collect();
    }

    /// The address of a server of one's own, if one is given.
    pub(super) fn address(&self) -> Option<Address> {
        Address::parse(&self.address).ok()
    }

    /// Keeps another address. The models were the old one's.
    pub(super) fn set_address(&mut self, address: &Address) {
        if self.address != address.as_str() {
            self.address = address.as_str().to_owned();
            self.custom = ServicePrefs::default();
        }
    }

    pub(super) fn custom_edits(&self) -> bool {
        self.custom_edits
    }

    pub(super) fn set_custom_edits(&mut self, on: bool) {
        self.custom_edits = on;
    }

    pub(super) fn outside(&self) -> &[OutsideServer] {
        &self.outside
    }

    pub(super) fn outside_mut(&mut self) -> &mut Vec<OutsideServer> {
        &mut self.outside
    }

    pub(super) fn width(&self) -> Option<f32> {
        self.width.filter(|width| width.is_finite())
    }

    pub(super) fn set_width(&mut self, width: f32) {
        self.width = Some(width);
    }
}

/// The choices as they are now.
pub(super) fn current(cx: &App) -> AiPrefs {
    state::current(cx).ai
}

/// Changes them, in every window.
pub(super) fn update(cx: &mut App, change: impl FnOnce(&mut AiPrefs)) {
    state::update(cx, |state| change(&mut state.ai));
    cx.refresh_windows();
}
