//! Collections of named project entities: materials, objects, signals,
//! excitations, …
//!
//! A [`Collection`] gives each entity a stable id, keeps names unique and
//! lists entities in id order. Each section wraps one and adds its own
//! create and update logic.

use crate::data::{project::ProjectError, siv::StableIndexVector};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::marker::PhantomData;

/// A typed id of an entity in a [`Collection`].
pub trait EntityId: Copy + Eq + Ord + std::fmt::Display {
    fn from_index(index: usize) -> Self;
    fn index(self) -> usize;
}

/// Defines a transparent id newtype, such as `MaterialId(usize)`.
macro_rules! entity_id {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        #[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
        #[derive(
            Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash,
            serde::Serialize, serde::Deserialize,
        )]
        #[serde(transparent)]
        pub struct $name(pub usize);

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                write!(f, "{}", self.0)
            }
        }

        impl $crate::data::collection::EntityId for $name {
            fn from_index(index: usize) -> Self {
                Self(index)
            }

            fn index(self) -> usize {
                self.0
            }
        }
    };
}
pub(crate) use entity_id;

/// A named entity.
pub trait Entity {
    /// What the entity is, for messages: "material".
    const KIND: &'static str;

    fn name(&self) -> &str;
}

#[derive(Debug, Clone)]
pub struct Collection<I, T> {
    items: StableIndexVector<T>,
    _id: PhantomData<fn() -> I>,
}

impl<I, T> Default for Collection<I, T> {
    fn default() -> Self {
        Self {
            items: StableIndexVector::new(),
            _id: PhantomData,
        }
    }
}

impl<I: EntityId, T: Entity> Collection<I, T> {
    pub fn get(&self, id: I) -> Option<&T> {
        self.items.get(id.index())
    }

    pub fn get_mut(&mut self, id: I) -> Option<&mut T> {
        self.items.get_mut(id.index())
    }

    pub fn contains(&self, id: I) -> bool {
        self.get(id).is_some()
    }

    pub fn is_empty(&self) -> bool {
        self.items.ids().is_empty()
    }

    /// Every entity, in id order.
    pub fn iter(&self) -> impl Iterator<Item = (I, &T)> {
        let mut entities: Vec<_> = (&self.items)
            .into_iter()
            .map(|(&index, entity)| (I::from_index(index), entity))
            .collect();
        entities.sort_unstable_by_key(|(id, _)| *id);
        entities.into_iter()
    }

    pub fn ids(&self) -> Vec<I> {
        self.iter().map(|(id, _)| id).collect()
    }

    /// Checks a name for an entity, `except` itself when renaming, and
    /// returns it trimmed. Names must not be empty and are unique.
    pub fn check_name(&self, name: &str, except: Option<I>) -> Result<String, ProjectError> {
        check_name(
            T::KIND,
            name,
            self.iter()
                .filter(|(id, _)| Some(*id) != except)
                .map(|(_, entity)| entity.name()),
        )
    }

    pub fn push(&mut self, entity: T) -> I {
        I::from_index(self.items.push(entity))
    }

    pub fn remove(&mut self, id: I) -> Option<T> {
        self.items.try_remove(id.index())
    }

    /// Removes every entity; new ones get ids from 0 again.
    pub fn take_all(&mut self) -> Vec<T> {
        std::mem::take(&mut self.items)
            .into_iter()
            .map(|(_, entity)| entity)
            .collect()
    }

    /// Checks loaded names: not empty, trimmed and unique.
    pub(crate) fn validate_names(&self) -> Result<(), String> {
        let mut names = Vec::new();
        for (_, entity) in self.iter() {
            let name = check_name(T::KIND, entity.name(), names.iter().copied())
                .map_err(|error| error.to_string())?;
            if name != entity.name() {
                return Err(format!(
                    "{} name '{}' is not trimmed",
                    T::KIND,
                    entity.name()
                ));
            }
            names.push(entity.name());
        }
        Ok(())
    }
}

/// Checks the name of an entity of `kind` against the others' names and
/// returns it trimmed.
pub(crate) fn check_name<'a>(
    kind: &'static str,
    name: &str,
    mut others: impl Iterator<Item = &'a str>,
) -> Result<String, ProjectError> {
    let name = name.trim();
    if name.is_empty() {
        return Err(ProjectError::EmptyEntityName(kind));
    }
    if others.any(|other| other == name) {
        return Err(ProjectError::DuplicateName {
            collection: kind,
            name: name.to_owned(),
        });
    }
    Ok(name.to_owned())
}

/// A collection's schema: an object from ids, as strings, to entities.
#[cfg(feature = "openapi")]
macro_rules! collection_schema {
    ($name:ident, $item:ident) => {
        impl utoipa::PartialSchema for $name {
            fn schema() -> utoipa::openapi::RefOr<utoipa::openapi::schema::Schema> {
                <std::collections::BTreeMap<String, $item> as utoipa::PartialSchema>::schema()
            }
        }

        impl utoipa::ToSchema for $name {
            fn schemas(
                schemas: &mut Vec<(
                    String,
                    utoipa::openapi::RefOr<utoipa::openapi::schema::Schema>,
                )>,
            ) {
                schemas.push((
                    <$item as utoipa::ToSchema>::name().into(),
                    <$item as utoipa::PartialSchema>::schema(),
                ));
                <$item as utoipa::ToSchema>::schemas(schemas);
            }
        }
    };
}
#[cfg(feature = "openapi")]
pub(crate) use collection_schema;

impl<I, T: Serialize> Serialize for Collection<I, T> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.items.serialize(serializer)
    }
}

impl<'de, I, T: Deserialize<'de>> Deserialize<'de> for Collection<I, T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(Self {
            items: StableIndexVector::deserialize(deserializer)?,
            _id: PhantomData,
        })
    }
}
