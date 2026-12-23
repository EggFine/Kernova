//! The settings a file is made of, one by one.
//!
//! An edit records which of them it changed, and from what to what, rather
//! than the whole paragraph, shape or page it changed them in. So two
//! changes to different settings of the same thing do not touch each other,
//! and undoing one leaves the other.

/// What a setting was, and what it became.
#[derive(Clone, Debug, PartialEq)]
pub struct Change<A> {
    pub old: A,
    pub new: A,
}

impl<A> Change<A> {
    pub fn new(old: A, new: A) -> Self {
        Change { old, new }
    }

    /// The change that takes this one back.
    pub fn inverted(self) -> Self {
        Change {
            old: self.new,
            new: self.old,
        }
    }
}

impl<A: Attribute> Change<A> {
    /// Whether both change the same setting.
    pub fn is_of_same_setting(&self, other: &Self) -> bool {
        self.new.is_same_setting(&other.new)
    }
}

impl<A: Clone + PartialEq> Change<A> {
    /// This change and the one of the same setting made right after it, as
    /// one: `None` if they come to nothing.
    pub fn joined(&self, next: &Self) -> Option<Self> {
        (self.old != next.new).then(|| Change::new(self.old.clone(), next.new.clone()))
    }

    /// The change once `other`, of the same setting and made at the same
    /// time, was made: `None` if nothing is left to change, as when both
    /// made it the same or the other one `wins`.
    pub fn after(&self, other: &Self, wins: bool) -> Option<Self> {
        (wins && self.new != other.new).then(|| Change::new(other.new.clone(), self.new.clone()))
    }
}

/// Adds the change made after `changes` to them, as a part of the one of the
/// same setting if there is one.
pub fn push_change<A: Attribute>(changes: &mut Vec<Change<A>>, next: Change<A>) {
    let same = |change: &Change<A>| change.is_of_same_setting(&next);
    match changes.iter().position(same) {
        None => changes.push(next),
        Some(at) => match changes[at].joined(&next) {
            Some(both) => changes[at] = both,
            None => drop(changes.remove(at)),
        },
    }
}

/// Changes of the same thing made at the same time as `others`, once those
/// were made. Of two that change one setting, `wins` says whether these
/// stay.
pub fn changes_after<A: Attribute>(
    changes: &[Change<A>],
    others: &[Change<A>],
    wins: bool,
) -> Vec<Change<A>> {
    let after = changes.iter().filter_map(|change| {
        let same = |other: &&Change<A>| change.is_of_same_setting(other);
        match others.iter().find(same) {
            None => Some(change.clone()),
            Some(other) => change.after(other, wins),
        }
    });
    after.collect()
}

/// One setting of something, with a value for it.
pub trait Attribute: Clone + PartialEq {
    /// What it is a setting of.
    type Owner;

    /// Adds a change for each setting that differs between two owners.
    fn compare(old: &Self::Owner, new: &Self::Owner, changes: &mut Vec<Change<Self>>);

    /// The same setting as `owner` has it.
    fn of(&self, owner: &Self::Owner) -> Self;

    /// Gives `owner` this value of the setting.
    fn put(&self, owner: &mut Self::Owner);

    /// Whether both are values of the same setting.
    fn is_same_setting(&self, other: &Self) -> bool;

    /// The settings that differ between two owners.
    fn changes(old: &Self::Owner, new: &Self::Owner) -> Vec<Change<Self>> {
        let mut changes = Vec::new();
        Self::compare(old, new, &mut changes);
        changes
    }
}

/// Makes a change to `owner` if it still has the old value.
pub fn make<A: Attribute>(change: &Change<A>, owner: &mut A::Owner) -> bool {
    let fits = change.old.of(owner) == change.old;
    if fits {
        change.new.put(owner);
    }
    fits
}

/// Defines the settings of a struct: a variant for each field, or for each
/// setting of a field that has settings of its own (`@in`). `all` names every
/// field of the struct, so that adding one without a setting for it does not
/// compile.
#[macro_export]
macro_rules! attributes {
    (
        $(#[$meta:meta])*
        $name:ident of $owner:ty, all $all:pat =>
        $($(#[$doc:meta])* $variant:ident($ty:ty) = $($field:ident).+;)*
        $(@in $nested:ident($nested_ty:ty) = $nested_field:ident;)*
    ) => {
        $(#[$meta])*
        #[derive(Clone, Debug, PartialEq)]
        pub enum $name {
            $($(#[$doc])* $variant($ty),)*
            $($nested($nested_ty),)*
        }

        impl $crate::Attribute for $name {
            type Owner = $owner;

            fn compare(old: &$owner, new: &$owner, changes: &mut Vec<$crate::Change<Self>>) {
                // Every field has its setting.
                #[allow(unused_variables)]
                let $all = old;
                $(if old.$($field).+ != new.$($field).+ {
                    changes.push($crate::Change::new(
                        $name::$variant(old.$($field).+.clone()),
                        $name::$variant(new.$($field).+.clone()),
                    ));
                })*
                $({
                    let nested = <$nested_ty as $crate::Attribute>::changes(&old.$nested_field, &new.$nested_field);
                    changes.extend(nested.into_iter().map(|change| {
                        $crate::Change::new($name::$nested(change.old), $name::$nested(change.new))
                    }));
                })*
            }

            fn of(&self, owner: &$owner) -> Self {
                match self {
                    $($name::$variant(_) => $name::$variant(owner.$($field).+.clone()),)*
                    $($name::$nested(value) => $name::$nested(value.of(&owner.$nested_field)),)*
                }
            }

            fn put(&self, owner: &mut $owner) {
                match self {
                    $($name::$variant(value) => owner.$($field).+ = value.clone(),)*
                    $($name::$nested(value) => value.put(&mut owner.$nested_field),)*
                }
            }

            fn is_same_setting(&self, other: &Self) -> bool {
                match (self, other) {
                    $(($name::$nested(a), $name::$nested(b)) => a.is_same_setting(b),)*
                    _ => std::mem::discriminant(self) == std::mem::discriminant(other),
                }
            }
        }
    };
}
