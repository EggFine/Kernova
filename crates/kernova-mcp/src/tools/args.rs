//! What an agent gives a tool, and how it is told that a call is wrong.

use kernova_document::{Color, ThemeColor, ThemeSlot};
use serde_json::{Map, Value};
use std::fmt;

/// Why a tool call was refused. The message is written for the agent that
/// made the call, saying what to do instead.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolError(String);

impl ToolError {
    pub(crate) fn new(message: impl Into<String>) -> Self {
        ToolError(message.into())
    }

    pub fn message(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ToolError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ToolError {}

/// A call's arguments, read with checks that explain what is wrong.
pub(crate) struct Args<'a> {
    map: Option<&'a Map<String, Value>>,
}

impl<'a> Args<'a> {
    pub(crate) fn new(arguments: &'a Value) -> Result<Self, ToolError> {
        match arguments {
            Value::Null => Ok(Args { map: None }),
            Value::Object(map) => Ok(Args { map: Some(map) }),
            _ => Err(ToolError::new("The arguments must be a JSON object.")),
        }
    }

    /// Refuses arguments the tool does not take, which are usually typos.
    pub(crate) fn allow(&self, names: &[&str]) -> Result<(), ToolError> {
        let Some(map) = self.map else {
            return Ok(());
        };
        if let Some(unknown) = map.keys().find(|key| !names.contains(&key.as_str())) {
            let accepted = if names.is_empty() {
                "no arguments".to_owned()
            } else {
                names.join(", ")
            };
            return Err(ToolError::new(format!(
                "Unknown argument `{unknown}`. This tool takes {accepted}."
            )));
        }
        Ok(())
    }

    /// What was given, `null` counting as nothing given.
    pub(crate) fn get(&self, name: &str) -> Option<&'a Value> {
        self.map?.get(name).filter(|value| !value.is_null())
    }

    pub(crate) fn str(&self, name: &str) -> Result<Option<&'a str>, ToolError> {
        match self.get(name) {
            None => Ok(None),
            Some(Value::String(text)) => Ok(Some(text)),
            Some(_) => Err(ToolError::new(format!("`{name}` must be a string."))),
        }
    }

    pub(crate) fn required_str(&self, name: &str) -> Result<&'a str, ToolError> {
        self.str(name)?
            .ok_or_else(|| ToolError::new(format!("`{name}` is required.")))
    }

    pub(crate) fn bool(&self, name: &str) -> Result<Option<bool>, ToolError> {
        match self.get(name) {
            None => Ok(None),
            Some(Value::Bool(value)) => Ok(Some(*value)),
            Some(_) => Err(ToolError::new(format!("`{name}` must be true or false."))),
        }
    }

    pub(crate) fn number(&self, name: &str) -> Result<Option<f64>, ToolError> {
        match self.get(name) {
            None => Ok(None),
            Some(Value::Number(value)) => Ok(value.as_f64()),
            Some(_) => Err(ToolError::new(format!("`{name}` must be a number."))),
        }
    }

    /// A whole number from `min` to `max`.
    pub(crate) fn integer(&self, name: &str, min: u64, max: u64) -> Result<Option<u64>, ToolError> {
        let Some(value) = self.get(name) else {
            return Ok(None);
        };
        match value.as_u64() {
            Some(n) if (min..=max).contains(&n) => Ok(Some(n)),
            _ => Err(ToolError::new(format!(
                "`{name}` must be a whole number from {min} to {max}."
            ))),
        }
    }

    /// An array of whole numbers from `min` to `max`.
    pub(crate) fn integer_list(
        &self,
        name: &str,
        min: u64,
        max: u64,
    ) -> Result<Option<Vec<u64>>, ToolError> {
        let Some(value) = self.get(name) else {
            return Ok(None);
        };
        let error = || {
            ToolError::new(format!(
                "`{name}` must be an array of whole numbers from {min} to {max}."
            ))
        };
        let items = value.as_array().ok_or_else(error)?;
        items
            .iter()
            .map(|item| {
                item.as_u64()
                    .filter(|n| (min..=max).contains(n))
                    .ok_or_else(error)
            })
            .collect::<Result<Vec<_>, _>>()
            .map(Some)
    }

    /// An array of numbers.
    pub(crate) fn number_list(&self, name: &str) -> Result<Option<Vec<f64>>, ToolError> {
        let Some(value) = self.get(name) else {
            return Ok(None);
        };
        let error = || ToolError::new(format!("`{name}` must be an array of numbers."));
        let items = value.as_array().ok_or_else(error)?;
        items
            .iter()
            .map(|item| item.as_f64().ok_or_else(error))
            .collect::<Result<Vec<_>, _>>()
            .map(Some)
    }

    pub(crate) fn str_list(&self, name: &str) -> Result<Option<Vec<&'a str>>, ToolError> {
        let Some(value) = self.get(name) else {
            return Ok(None);
        };
        let items = value
            .as_array()
            .ok_or_else(|| ToolError::new(format!("`{name}` must be an array of strings.")))?;
        items
            .iter()
            .map(|item| {
                item.as_str()
                    .ok_or_else(|| ToolError::new(format!("`{name}` must be an array of strings.")))
            })
            .collect::<Result<Vec<_>, _>>()
            .map(Some)
    }

    /// One of a few words, each with what it stands for.
    pub(crate) fn choice<T: Clone>(
        &self,
        name: &str,
        choices: &[(&str, T)],
    ) -> Result<Option<T>, ToolError> {
        let Some(written) = self.str(name)? else {
            return Ok(None);
        };
        choices
            .iter()
            .find(|(word, _)| *word == written)
            .map(|(_, choice)| Some(choice.clone()))
            .ok_or_else(|| {
                let words: Vec<String> = choices
                    .iter()
                    .map(|(word, _)| format!("{word:?}"))
                    .collect();
                ToolError::new(format!(
                    "`{name}` cannot be {written:?}; use {}.",
                    either(&words)
                ))
            })
    }

    /// A number from `min` to `max`, in `unit`.
    pub(crate) fn number_in(
        &self,
        name: &str,
        min: f64,
        max: f64,
        unit: &str,
    ) -> Result<Option<f64>, ToolError> {
        match self.number(name)? {
            Some(value) if !(min..=max).contains(&value) => Err(ToolError::new(format!(
                "`{name}` must be from {min} to {max} {unit}."
            ))),
            value => Ok(value),
        }
    }

    /// A colour written `#RRGGBB`, or `Some(None)` for "", which takes the
    /// colour away.
    pub(crate) fn color(&self, name: &str) -> Result<Option<Option<Color>>, ToolError> {
        match self.str(name)? {
            None => Ok(None),
            Some("") => Ok(Some(None)),
            Some(hex) => match Color::from_hex(hex) {
                Some(color) => Ok(Some(Some(color))),
                None => Err(ToolError::new(format!(
                    "`{name}` must be a color written as \"#RRGGBB\", not {hex:?}."
                ))),
            },
        }
    }

    /// A colour as [`Args::color`] reads it, or one of the theme's by name,
    /// lighter or darker by a share: "accent1", "text2 lighter 40%".
    pub(crate) fn theme_or_fixed_color(
        &self,
        name: &str,
    ) -> Result<Option<Option<Color>>, ToolError> {
        match self.str(name)? {
            Some(asked) if !asked.is_empty() => match theme_color(asked) {
                Some(color) => Ok(Some(Some(color))),
                None => self.color(name).map_err(|_| {
                    ToolError::new(format!(
                        "`{name}` must be a color written as \"#RRGGBB\", or one of the theme's such as \"accent1\" or \"text2 lighter 40%\", not {asked:?}."
                    ))
                }),
            },
            _ => self.color(name),
        }
    }

    /// An array of objects, each read as arguments of its own that may only
    /// have the given names.
    pub(crate) fn objects(
        &self,
        name: &str,
        names: &[&str],
    ) -> Result<Option<Vec<Args<'a>>>, ToolError> {
        let Some(value) = self.get(name) else {
            return Ok(None);
        };
        let items = value
            .as_array()
            .ok_or_else(|| ToolError::new(format!("`{name}` must be an array of objects.")))?;
        items
            .iter()
            .map(|item| Args::inside(name, item, names))
            .collect::<Result<Vec<_>, _>>()
            .map(Some)
    }

    /// An object given within the argument `name`, which may only have the
    /// given names.
    pub(crate) fn inside(
        name: &str,
        item: &'a Value,
        names: &[&str],
    ) -> Result<Args<'a>, ToolError> {
        let map = item
            .as_object()
            .ok_or_else(|| ToolError::new(format!("Each of `{name}` must be an object.")))?;
        if let Some(unknown) = map.keys().find(|key| !names.contains(&key.as_str())) {
            return Err(ToolError::new(format!(
                "Unknown `{unknown}` in `{name}`. Each takes {}.",
                names.join(", ")
            )));
        }
        Ok(Args { map: Some(map) })
    }
}

/// Words joined as a sentence lists them: `a, b or c`.
fn either(words: &[String]) -> String {
    match words {
        [] => String::new(),
        [only] => only.clone(),
        [most @ .., last] => format!("{} or {last}", most.join(", ")),
    }
}

/// One of the theme's colours by name, such as "accent1", "accent1 lighter
/// 40%" or "text1 darker 5%".
fn theme_color(asked: &str) -> Option<Color> {
    const SLOTS: [(&str, ThemeSlot); 10] = [
        ("background1", ThemeSlot::Background1),
        ("text1", ThemeSlot::Text1),
        ("background2", ThemeSlot::Background2),
        ("text2", ThemeSlot::Text2),
        ("accent1", ThemeSlot::Accent1),
        ("accent2", ThemeSlot::Accent2),
        ("accent3", ThemeSlot::Accent3),
        ("accent4", ThemeSlot::Accent4),
        ("accent5", ThemeSlot::Accent5),
        ("accent6", ThemeSlot::Accent6),
    ];
    let words: String = asked.split_whitespace().collect();
    let words = words.to_ascii_lowercase();
    let (slot, shade) = SLOTS
        .iter()
        .find_map(|(name, slot)| Some((*slot, words.strip_prefix(name)?)))?;
    if shade.is_empty() {
        return Some(Color::theme(slot));
    }
    let share = |percent: &str| {
        let percent: f64 = percent.strip_suffix('%')?.parse().ok()?;
        (0.0..=100.0).contains(&percent).then_some(percent / 100.0)
    };
    let color = match shade.strip_prefix("lighter") {
        Some(percent) => ThemeColor::lighter(slot, share(percent)?),
        None => ThemeColor::darker(slot, share(shade.strip_prefix("darker")?)?),
    };
    Some(Color::theme(color))
}
