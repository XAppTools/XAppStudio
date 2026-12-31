// Adapted from Paron. See LICENSE-Paron.
//! The hashes by which Core Data finds the version of a model that a store was written with.
//!
//! All are SHA-256, of texts in UTF-8 and of numbers with the lowest byte first.

use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

use super::model::{Content, Entity, Model, Property, Relationship, lineage};
use sha2::{Digest, Sha256};

/// The hash of the entity at `index`, which has the ones of its parent and of what it inherits.
fn entity(model: &Model, index: usize, hashes: &[[u8; 32]]) -> [u8; 32] {
    let entity = &model.entities[index];
    let mut data = entity.name.as_bytes().to_vec();
    data.push(entity.is_abstract.into());
    if let Some(parent) = entity.parent {
        data.extend(hashes[parent]);
    }
    let mut properties = properties(model, index);
    properties.sort_by_cached_key(|(it, _)| in_order(&it.name));
    for (property, place) in properties.into_iter().filter(|(it, _)| !it.is_transient) {
        let inverse = match &property.content {
            Content::Relationship(it) => inverse(model, index, place, it),
            Content::Attribute(_) | Content::Fetch(_) => None,
        };
        data.extend(self::property(model, property, inverse));
    }
    data.extend(entity.hash_modifier.iter().flat_map(|it| it.bytes()));
    let mut constraints = constraints(entity);
    constraints.sort_by_cached_key(|it| in_order(it));
    data.extend(constraints.concat().bytes());
    Sha256::digest(data).into()
}

/// Compute parents before children, then hash the entities in Core Data name order.
pub(super) fn version(model: &Model) -> (Vec<[u8; 32]>, [u8; 32]) {
    let mut hashes = vec![[0; 32]; model.entities.len()];
    let mut done = vec![false; hashes.len()];
    let mut path = Vec::new();
    for index in 0..hashes.len() {
        let mut current = Some(index);
        while let Some(i) = current {
            if done[i] {
                break;
            }
            path.push(i);
            current = model.entities[i].parent;
        }
        while let Some(i) = path.pop() {
            hashes[i] = entity(model, i, &hashes);
            done[i] = true;
        }
    }
    let mut order: Vec<_> = (0..hashes.len()).collect();
    order.sort_by_cached_key(|&i| in_order(&model.entities[i].name));
    let mut checksum = Sha256::new();
    for i in order {
        checksum.update(hashes[i]);
    }
    (hashes, checksum.finalize().into())
}

/// The properties of the entity at `index` with the inherited ones, each with its place.
fn properties(model: &Model, index: usize) -> Vec<(&Property, (usize, usize))> {
    let owners = std::iter::successors(Some(index), |it| model.entities[*it].parent);
    let all = owners.flat_map(|owner| {
        let own = model.entities[owner].properties.iter().enumerate();
        own.map(move |(place, it)| (it, (owner, place)))
    });
    all.collect()
}

fn constraints(entity: &Entity) -> Vec<String> {
    entity.unique.iter().map(|it| it.join(".")).collect()
}

fn property(model: &Model, property: &Property, inverse: Option<&str>) -> [u8; 32] {
    let mut data = property.name.as_bytes().to_vec();
    let flags = u8::from(property.is_optional)
        | (u8::from(property.is_transient) << 1)
        | (u8::from(matches!(property.content, Content::Fetch(_))) << 2);
    data.extend([flags, 0]);
    data.extend(property.hash_modifier.iter().flat_map(|it| it.bytes()));
    let mut data = Sha256::digest(&data).to_vec();
    match &property.content {
        Content::Fetch(_) => return data.try_into().expect("SHA256 digest"),
        Content::Attribute(it) => {
            data.extend(it.kind.number().to_le_bytes());
            let choices = [it.is_external, it.stays_in_history];
            data.extend(choices.iter().filter(|it| **it).map(|_| 1));
        }
        Content::Relationship(it) => {
            data.extend(model.entities[it.destination].name.bytes());
            data.extend(inverse.unwrap_or_default().bytes());
            data.extend(it.most.to_le_bytes());
            data.extend(it.least.to_le_bytes());
            if it.is_ordered {
                data.extend([1, 0]);
            }
        }
    }
    Sha256::digest(data).into()
}

/// The name of the inverse in the hash of `entity`, for the relationship at `place`.
///
/// One that is its own inverse has none. An entity that inherits the relationship has only a name
/// that the destination knows, and the inverse can be in another entity.
fn inverse<'a>(
    model: &'a Model,
    entity: usize,
    place: (usize, usize),
    relationship: &Relationship,
) -> Option<&'a str> {
    let (holder, index) = relationship.inverse.filter(|it| *it != place)?;
    let name = &model.entities[holder].properties[index].name;
    let is_known = || {
        let destination = &model.entities[relationship.destination];
        let properties = lineage(&model.entities, destination).flat_map(|it| &it.properties);
        let mut relationships =
            properties.filter(|it| matches!(it.content, Content::Relationship(_)));
        relationships.any(|it| it.name == *name)
    };
    (place.0 == entity || is_known()).then_some(name)
}

/// The key for the order of names: `B`, `_a`, `a10`, `a9`, `e`, `é`, `f`.
fn in_order(name: &str) -> String {
    name.nfd().collect()
}

/// The first two names without a fixed order in each list that Core Data sorts for the hashes, with
/// the name of the entity, which is empty for the list of the entities.
///
/// The transient properties are not in a hash, but they can change the order of the others.
pub(super) fn without_order(model: &Model) -> Vec<(&str, [String; 2])> {
    let entities = model.entities.iter().map(|it| it.name.clone());
    let mut lists = vec![("", entities.collect())];
    for (index, entity) in model.entities.iter().enumerate() {
        let properties = properties(model, index).into_iter();
        let names = properties.map(|(it, _)| it.name.clone());
        lists.push((&entity.name, names.collect()));
        lists.push((&entity.name, constraints(entity)));
    }
    let first = |names: &[String]| {
        names.iter().enumerate().find_map(|(index, one)| {
            let mut others = names[index + 1..].iter();
            let other = others.find(|it| has_no_order(one, it))?;
            Some([one.clone(), other.clone()])
        })
    };
    let pairs = lists.into_iter();
    let pairs =
        pairs.filter_map(|(entity, names): (_, Vec<String>)| Some((entity, first(&names)?)));
    pairs.collect()
}

/// Whether Core Data has no fixed order for two names, such as `reçu` and `référence`.
///
/// Its comparison of texts can then give another result when the texts change places. This is where
/// one name has an accent, and the other one has a new letter with an accent. It also skips what is
/// the same at the start, which matters for the order of several accents on one letter.
pub(super) fn has_no_order(one: &str, other: &str) -> bool {
    if one.is_ascii() || other.is_ascii() {
        return false;
    }
    let same = one.chars().zip(other.chars());
    let same = same.take_while(|(one, other)| one == other);
    let start = same.map(|(it, _)| it.len_utf8()).sum::<usize>();
    let order = one[start..].nfd().cmp(other[start..].nfd());
    if order != in_order(one).cmp(&in_order(other)) {
        return true;
    }
    let is_accent = |letter: &char| {
        // The later parts of a Korean syllable are like accents.
        is_combining_mark(*letter) || matches!(letter, '\u{1160}'..='\u{11ff}')
    };
    let [ones, others] = [one, other].map(|it| it.nfd().collect::<Vec<char>>());
    let same = ones.iter().zip(&others);
    let start = same.take_while(|(one, other)| one == other).count();
    match (&ones[start..], &others[start..]) {
        ([], []) => one != other,
        ([accent, ..], [letter, next, ..]) | ([letter, next, ..], [accent, ..])
            if is_accent(accent) && !is_accent(letter) =>
        {
            start > 0 && is_accent(next)
        }
        _ => false,
    }
}
