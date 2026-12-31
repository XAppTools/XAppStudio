// Adapted from Paron. See LICENSE-Paron.
//! The keyed archive that Core Data reads a model from.

use super::{
    model::{Derivation, Fetch},
    predicate::{Expression, Predicate},
};
use std::collections::BTreeMap;

use super::model::{
    Attribute, AttributeKind, Content, Decimal, Entity, Index, IndexElement, Limit, Model,
    Property, Relationship, Value,
};
use plist::Value as Plist;

/// The versions that the `momc` of Xcode 27.2 writes into a model.
const TOOL_VERSION: f64 = 25436.0;
const XCODE_VERSION: i64 = 270_200;

/// The place of an object in the archive.
#[derive(Clone, Copy)]
struct Id(usize);

/// No object. The archive has it at the first place.
const NOTHING: Id = Id(0);

/// The classes with others than `NSObject` above them.
const CLASSES: &[(&str, &[&str])] = &[
    ("NSFetchRequest", &["NSPersistentStoreRequest"]),
    ("NSAttributeDescription", &["NSPropertyDescription"]),
    (
        "NSDerivedAttributeDescription",
        &["NSAttributeDescription", "NSPropertyDescription"],
    ),
    ("NSFunctionExpression", &["NSExpression"]),
    ("NSFetchedPropertyDescription", &["NSPropertyDescription"]),
    ("NSEqualityPredicateOperator", &["NSPredicateOperator"]),
    (
        "NSSubstringPredicateOperator",
        &["NSStringPredicateOperator", "NSPredicateOperator"],
    ),
    ("NSInPredicateOperator", &["NSPredicateOperator"]),
    (
        "NSLikePredicateOperator",
        &[
            "NSMatchingPredicateOperator",
            "NSStringPredicateOperator",
            "NSPredicateOperator",
        ],
    ),
    ("NSBetweenPredicateOperator", &["NSPredicateOperator"]),
    ("NSCompoundPredicate", &["NSPredicate"]),
    ("NSTruePredicate", &["NSPredicate"]),
    ("NSFalsePredicate", &["NSPredicate"]),
    ("NSVariableExpression", &["NSExpression"]),
    ("NSAggregateExpression", &["NSExpression"]),
    ("NSComparisonPredicate", &["NSPredicate"]),
    ("NSComparisonPredicateOperator", &["NSPredicateOperator"]),
    ("NSConstantValueExpression", &["NSExpression"]),
    (
        "NSDecimalNumberPlaceholder",
        &["NSDecimalNumber", "NSNumber", "NSValue"],
    ),
    (
        "NSKeyPathExpression",
        &["NSFunctionExpression", "NSExpression"],
    ),
    ("NSKeyPathSpecifierExpression", &["NSExpression"]),
    (
        "NSMatchingPredicateOperator",
        &["NSStringPredicateOperator", "NSPredicateOperator"],
    ),
    ("NSMutableArray", &["NSArray"]),
    ("NSMutableDictionary", &["NSDictionary"]),
    ("NSRelationshipDescription", &["NSPropertyDescription"]),
    ("NSSelfExpression", &["NSExpression"]),
];

fn text(text: &str) -> Plist {
    Plist::String(text.to_string())
}

fn integer(value: impl Into<i64>) -> Plist {
    Plist::Integer(value.into().into())
}

fn real(value: f64) -> Plist {
    Plist::Real(value)
}

fn dictionary(entries: Vec<(&str, Plist)>) -> Plist {
    let entries = entries.into_iter().map(|(key, it)| (key.to_string(), it));
    Plist::Dictionary(entries.collect())
}

/// How a binary property list writes the place of another object.
impl From<Id> for Plist {
    fn from(id: Id) -> Self {
        Plist::Uid(plist::Uid::new(id.0 as u64))
    }
}

struct Archive {
    objects: Vec<Plist>,
    texts: BTreeMap<String, Id>,
    classes: BTreeMap<&'static str, Id>,
}

impl Archive {
    /// A place for an object that others name before it is written.
    fn reserve(&mut self) -> Id {
        self.add(Plist::Boolean(false))
    }

    fn add(&mut self, object: Plist) -> Id {
        self.objects.push(object);
        Id(self.objects.len() - 1)
    }

    fn text(&mut self, value: &str) -> Id {
        if let Some(id) = self.texts.get(value) {
            return *id;
        }
        // As a plain text, this one is the name of nothing.
        let id = if value == "$null" {
            self.object("NSString", vec![("NS.string", text(value))])
        } else {
            self.add(text(value))
        };
        self.texts.insert(value.to_string(), id);
        id
    }

    fn text_or_nothing(&mut self, value: Option<&str>) -> Id {
        value.map_or(NOTHING, |it| self.text(it))
    }

    fn class(&mut self, name: &'static str) -> Id {
        if let Some(id) = self.classes.get(name) {
            return *id;
        }
        let above = CLASSES.iter().find(|(class, _)| *class == name);
        let above = above.map_or(&[][..], |(_, above)| above);
        let all = [&[name], above, &["NSObject"]].concat();
        let id = self.add(dictionary(vec![
            ("$classname", text(name)),
            (
                "$classes",
                Plist::Array(all.into_iter().map(text).collect()),
            ),
        ]));
        self.classes.insert(name, id);
        id
    }

    fn write(&mut self, id: Id, class: &'static str, mut fields: Vec<(&str, Plist)>) {
        fields.push(("$class", self.class(class).into()));
        self.objects[id.0] = dictionary(fields);
    }

    fn object(&mut self, class: &'static str, fields: Vec<(&str, Plist)>) -> Id {
        let id = self.reserve();
        self.write(id, class, fields);
        id
    }

    /// An `NSArray`, an `NSSet`, or a kind of them.
    fn list(&mut self, class: &'static str, items: Vec<Id>) -> Id {
        let items = items.into_iter().map(Plist::from).collect();
        self.object(class, vec![("NS.objects", Plist::Array(items))])
    }

    fn texts(&mut self, items: &[String]) -> Id {
        let items = items.iter().map(|it| self.text(it)).collect();
        self.list("NSMutableArray", items)
    }

    fn map(&mut self, class: &'static str, entries: Vec<(&str, Id)>) -> Id {
        let (keys, values): (Vec<_>, Vec<_>) = entries
            .into_iter()
            .map(|(key, value)| (Plist::from(self.text(key)), Plist::from(value)))
            .unzip();
        let fields = vec![
            ("NS.keys", Plist::Array(keys)),
            ("NS.objects", Plist::Array(values)),
        ];
        self.object(class, fields)
    }

    fn user_info(&mut self, entries: &[(String, String)]) -> Id {
        let entries = entries
            .iter()
            .map(|(key, value)| (&**key, self.text(value)));
        let entries = entries.collect();
        self.map("NSDictionary", entries)
    }

    fn value(&mut self, value: &Value) -> Id {
        match value {
            Value::Boolean(value) => self.add(Plist::Boolean(*value)),
            Value::Integer(value) => self.add(integer(*value)),
            Value::Real(value) => self.add(real(*value)),
            Value::Decimal(value) => self.decimal(*value),
            Value::Text(value) => self.text(value),
            Value::Date(value) => self.object("NSDate", vec![("NS.time", real(*value))]),
        }
    }

    fn decimal(&mut self, value: Decimal) -> Id {
        let bytes = value.mantissa.to_le_bytes();
        // The digits of the mantissa in base 65536.
        let length = (128 - value.mantissa.leading_zeros()).div_ceil(16);
        let fields = vec![
            ("NS.exponent", integer(value.exponent)),
            ("NS.length", integer(length)),
            ("NS.negative", Plist::Boolean(value.is_negative)),
            ("NS.compact", Plist::Boolean(value.mantissa != 0)),
            ("NS.mantissa.bo", integer(1)),
            ("NS.mantissa", Plist::Data(bytes.to_vec())),
        ];
        self.object("NSDecimalNumberPlaceholder", fields)
    }

    /// `SELF`, or `SELF.<key>` for the length of a text and the time of a date.
    fn compared(&mut self, key: Option<&str>) -> Id {
        let this = self.object("NSSelfExpression", vec![("NSExpressionType", integer(1))]);
        let Some(key) = key else {
            return this;
        };
        self.key_path(key, this, false)
    }

    fn key_path(&mut self, key: &str, this: Id, variable: bool) -> Id {
        let key_path = variable || key.contains('.');
        let key = self.text(key);
        let fields = vec![("NSExpressionType", integer(10)), ("NSKeyPath", key.into())];
        let path = self.object("NSKeyPathSpecifierExpression", fields);
        let arguments = self.list("NSMutableArray", vec![path]);
        let selector = self.text(if key_path {
            "valueForKeyPath:"
        } else {
            "valueForKey:"
        });
        let fields = vec![
            ("NSExpressionType", integer(if variable { 4 } else { 3 })),
            ("NSOperand", this.into()),
            ("NSSelectorName", selector.into()),
            ("NSArguments", arguments.into()),
        ];
        self.object("NSKeyPathExpression", fields)
    }

    /// The condition that a value must meet, and the number of the error when it does not.
    fn limit(&mut self, limit: &Limit, kind: AttributeKind) -> (Id, i32) {
        let (key, error) = match kind {
            AttributeKind::String => (Some("length"), 1660),
            AttributeKind::Date => (Some("timeIntervalSinceReferenceDate"), 1630),
            _ => (None, 1610),
        };
        let compare = |archive: &mut Self, operator: i32, value: &Value| {
            // The time of the date, and not the date itself.
            let value = match value {
                Value::Date(seconds) => archive.add(real(*seconds)),
                other => archive.value(other),
            };
            let fields = vec![
                ("NSOperatorType", integer(operator)),
                ("NSVariant", integer(operator)),
                ("NSModifier", integer(0)),
                ("NSOptions", integer(0)),
            ];
            let operator = archive.object("NSComparisonPredicateOperator", fields);
            (archive.compared(key), operator, value)
        };
        let ((left, operator, value), error) = match limit {
            Limit::Least(value) => (compare(self, 3, value), error + 10),
            Limit::Most(value) => (compare(self, 1, value), error),
            Limit::Pattern(pattern) => {
                let fields = vec![
                    ("NSOperatorType", integer(6)),
                    ("NSModifier", integer(0)),
                    ("NSFlags", integer(0)),
                ];
                let operator = self.object("NSMatchingPredicateOperator", fields);
                ((self.compared(None), operator, self.text(pattern)), 1680)
            }
        };
        let fields = vec![
            ("NSExpressionType", integer(0)),
            ("NSConstantValue", value.into()),
        ];
        let right = self.object("NSConstantValueExpression", fields);
        let fields = vec![
            ("NSPredicateOperator", operator.into()),
            ("NSLeftExpression", left.into()),
            ("NSRightExpression", right.into()),
        ];
        (self.object("NSComparisonPredicate", fields), error)
    }

    fn attribute(&mut self, attribute: &Attribute) -> Vec<(&'static str, Plist)> {
        let kind = attribute.kind;
        let class = attribute.class.as_deref().or(class_of(kind));
        let class = self.text_or_nothing(class);
        let transformer = self.text_or_nothing(attribute.transformer.as_deref());
        let default = attribute.default.as_ref();
        let default = default.map_or(NOTHING, |it| self.value(it));
        let flags = [(attribute.is_external, 4), (attribute.stays_in_history, 16)];
        let flags = flags
            .iter()
            .filter(|(is_set, _)| *is_set)
            .map(|it| it.1)
            .sum::<i32>();
        let mut fields = vec![
            ("NSAttributeType", integer(kind.number())),
            ("NSAttributeValueClassName", class.into()),
            ("NSValueTransformerName", transformer.into()),
            ("NSDefaultValue", default.into()),
            ("NSFlagsKey", integer(flags)),
        ];
        if attribute.is_encrypted {
            fields.push(("NSAllowsCloudEncryption", Plist::Boolean(true)));
        }
        if !attribute.limits.is_empty() {
            let limits = attribute.limits.iter().map(|it| self.limit(it, kind));
            let (conditions, errors): (Vec<_>, Vec<_>) = limits.unzip();
            let errors = errors.into_iter().map(|it| self.add(integer(it))).collect();
            let conditions = self.list("NSArray", conditions);
            let errors = self.list("NSArray", errors);
            fields.push(("NSValidationPredicates", conditions.into()));
            fields.push(("NSValidationWarnings", errors.into()));
        }
        fields
    }

    fn index(&mut self, index: &Index, entity: Id) -> Id {
        let id = self.reserve();
        let mut elements = Vec::new();
        for element in &index.elements {
            let property = self.text(&element.property);
            let fields = vec![
                ("NSPropertyName", property.into()),
                ("NSFetchIndexElementType", integer(element.is_spatial)),
                ("NSAscending", Plist::Boolean(element.is_ascending)),
                ("NSFetchIndexDescription", id.into()),
            ];
            elements.push(self.object("NSFetchIndexElementDescription", fields));
        }
        let elements = self.list("NSArray", elements);
        let name = self.text(&index.name);
        let fields = vec![
            ("NSIndexName", name.into()),
            ("NSIndexElements", elements.into()),
            ("NSPartialIndexPredicate", NOTHING.into()),
            ("NSEntity", entity.into()),
        ];
        self.write(id, "NSFetchIndexDescription", fields);
        id
    }
}

/// The class of the values of an attribute, when the author does not choose one.
pub(super) fn class_of(kind: AttributeKind) -> Option<&'static str> {
    Some(match kind {
        AttributeKind::Undefined | AttributeKind::Transformable => return None,
        AttributeKind::Integer16
        | AttributeKind::Integer32
        | AttributeKind::Integer64
        | AttributeKind::Double
        | AttributeKind::Float
        | AttributeKind::Boolean => "NSNumber",
        AttributeKind::Decimal => "NSDecimalNumber",
        AttributeKind::String => "NSString",
        AttributeKind::Date => "NSDate",
        AttributeKind::Binary => "NSData",
        AttributeKind::Uuid => "NSUUID",
        AttributeKind::Uri => "NSURL",
    })
}

/// The bits by which Core Data finds what a property has. Some are set when it has nothing.
fn bits(property: &Property) -> i32 {
    let has_limits = matches!(&property.content, Content::Attribute(it) if !it.limits.is_empty());
    let is_encrypted = matches!(&property.content, Content::Attribute(it) if it.is_encrypted);
    let is_ordered = matches!(&property.content, Content::Relationship(it) if it.is_ordered);
    let bits = [
        (true, 0x1),
        (property.is_optional, 0x2),
        (
            matches!(&property.content, Content::Fetch(_))
                || matches!(&property.content,Content::Attribute(a) if a.derivation.is_some()),
            4,
        ),
        (property.is_transient, 0x8),
        (!has_limits, 0x30),
        (property.user_info.is_empty(), 0x40),
        (property.hash_modifier.is_none(), 0x80),
        (property.spotlight.is_indexed, 0x100),
        (property.spotlight.has_files, 0x200),
        (is_ordered, 0x400),
        (is_encrypted, 0x800),
    ];
    bits.iter()
        .filter(|(is_set, _)| *is_set)
        .map(|it| it.1)
        .sum()
}

/// The places of the entities and of their properties, which name each other in circles.
struct Places {
    model: Id,
    entities: Vec<Id>,
    properties: Vec<Vec<Id>>,
}

/// The archive of a model, as a property list.
pub(super) fn write(model: &Model) -> Plist {
    let mut archive = Archive {
        objects: vec![text("$null")],
        texts: BTreeMap::new(),
        classes: BTreeMap::new(),
    };
    let root = archive.reserve();
    let entities = model.entities.iter();
    let properties = entities.clone().map(|entity| {
        let properties = entity.properties.iter();
        properties.map(|_| archive.reserve()).collect()
    });
    let properties = properties.collect();
    let places = Places {
        model: root,
        entities: entities.clone().map(|_| archive.reserve()).collect(),
        properties,
    };
    for index in 0..model.entities.len() {
        write_entity(&mut archive, model, &places, index);
    }
    let names = model.entities.iter().zip(&places.entities);
    let names = names.map(|(entity, id)| (&*entity.name, *id)).collect();
    let entities = archive.map("NSMutableDictionary", names);
    let templates = if model.requests.is_empty() {
        NOTHING
    } else {
        let entries = model
            .requests
            .iter()
            .map(|(name, fetch)| (name.as_str(), archive.fetch(fetch, &places)))
            .collect();
        archive.map("NSMutableDictionary", entries)
    };
    let identifier = archive.text(&model.identifier);
    let identifiers = archive.list("NSSet", vec![identifier]);
    let mut fields = vec![
        ("NSEntities", entities.into()),
        ("NSFetchRequestTemplates", templates.into()),
        ("NSVersionIdentifiers", identifiers.into()),
        ("CDMCompilerToolVersion", real(TOOL_VERSION)),
        ("CDMCompilerXcodeVersion", integer(XCODE_VERSION)),
    ];
    if !model.configurations.is_empty() {
        let configurations = model.configurations.iter().map(|(name, members)| {
            let members = members.iter().map(|it| places.entities[*it]).collect();
            (&**name, archive.list("NSSet", members))
        });
        let configurations = configurations.collect();
        let configurations = archive.map("NSMutableDictionary", configurations);
        fields.push(("NSConfigurations", configurations.into()));
    }
    archive.write(root, "NSManagedObjectModel", fields);
    dictionary(vec![
        ("$version", integer(100_000)),
        ("$archiver", text("NSKeyedArchiver")),
        ("$top", dictionary(vec![("root", root.into())])),
        ("$objects", Plist::Array(archive.objects)),
    ])
}

fn write_entity(archive: &mut Archive, model: &Model, places: &Places, index: usize) {
    let entity = &model.entities[index];
    let id = places.entities[index];
    let mut properties = Vec::new();
    for (property, place) in entity.properties.iter().zip(&places.properties[index]) {
        write_property(archive, model, places, (property, *place, id));
        properties.push((&*property.name, *place));
    }
    let properties = archive.map("NSMutableDictionary", properties);
    let children = model.entities.iter().zip(&places.entities);
    let children = children.filter(|(child, _)| child.parent == Some(index));
    let children = children.map(|(child, id)| (&*child.name, *id)).collect();
    let children = archive.map("NSMutableDictionary", children);
    let parent = entity.parent.map_or(NOTHING, |it| places.entities[it]);
    let name = archive.text(&entity.name);
    // Without a name, an entity has this class too.
    let class = entity
        .class
        .as_deref()
        .filter(|it| *it != "NSManagedObject");
    let class = archive.text_or_nothing(class);
    let old_name = archive.text(entity.old_name.as_ref().unwrap_or(&entity.name));
    let hash_modifier = archive.text_or_nothing(entity.hash_modifier.as_deref());
    let user_info = archive.user_info(&entity.user_info);
    let mut fields = vec![
        ("NSEntityName", name.into()),
        ("NSClassNameForEntity", class.into()),
        ("NSProperties", properties.into()),
        ("NSSubentities", children.into()),
        ("NSSuperentity", parent.into()),
        ("NSManagedObjectModel", places.model.into()),
        ("NSRenamingIdentifier", old_name.into()),
        ("NSVersionHashModifier", hash_modifier.into()),
        ("NSUserInfo", user_info.into()),
    ];
    if entity.is_abstract {
        fields.push(("NSIsAbstract", Plist::Boolean(true)));
    }
    if !entity.indexes.is_empty() {
        fields.extend(write_indexes(archive, entity, id));
    }
    if !entity.unique.is_empty() {
        let unique = entity.unique.iter().map(|it| archive.texts(it)).collect();
        let unique = archive.list("NSMutableArray", unique);
        fields.push(("NSUniqueTuples", unique.into()));
    }
    archive.write(id, "NSEntityDescription", fields);
}

fn write_indexes(archive: &mut Archive, entity: &Entity, id: Id) -> [(&'static str, Plist); 2] {
    let indexes = entity.indexes.iter().map(|it| archive.index(it, id));
    let indexes = indexes.collect();
    let indexes = archive.list("NSMutableArray", indexes);
    // The form of old systems, which had only the ones with several properties.
    let is_new = |it: &IndexElement| it.is_spatial || it.is_relationship;
    let is_usual = |it: &&Index| !it.elements.iter().any(is_new);
    let compound = entity.indexes.iter().filter(is_usual);
    let compound = compound.filter(|it| it.elements.len() > 1);
    let compound = compound.map(|index| {
        let names = index.elements.iter().map(|it| it.property.clone());
        archive.texts(&names.collect::<Vec<_>>())
    });
    let compound = compound.collect();
    let compound = archive.list("NSMutableArray", compound);
    [
        ("NSFetchIndexDescriptions", indexes.into()),
        ("NSCompoundIndexes", compound.into()),
    ]
}

fn write_property(
    archive: &mut Archive,
    model: &Model,
    places: &Places,
    (property, id, entity): (&Property, Id, Id),
) {
    let (class, mut fields) = match &property.content {
        Content::Fetch(request) => {
            let name = archive.text(&model.entities[request.entity].name);
            let fetch = archive.fetch(request, places);
            (
                "NSFetchedPropertyDescription",
                vec![
                    ("NSIsReadOnly", Plist::Boolean(true)),
                    ("_NSFetchRequestEntityName", name.into()),
                    ("NSFetchRequest", fetch.into()),
                ],
            )
        }
        Content::Attribute(attribute) => {
            let mut fields = archive.attribute(attribute);
            if let Some(derived) = &attribute.derivation {
                let expression = archive.derivation(derived);
                fields.extend([
                    ("NSIsReadOnly", Plist::Boolean(true)),
                    ("NSDerivationExpression", expression.into()),
                    ("NSFilteringPredicate", NOTHING.into()),
                ]);
                ("NSDerivedAttributeDescription", fields)
            } else {
                ("NSAttributeDescription", fields)
            }
        }
        Content::Relationship(relationship) => (
            "NSRelationshipDescription",
            relationship_fields(archive, model, places, relationship),
        ),
    };
    let name = archive.text(&property.name);
    let old_name = archive.text(property.old_name.as_ref().unwrap_or(&property.name));
    fields.extend([
        ("NSPropertyName", name.into()),
        ("NSRenamingIdentifier", old_name.into()),
        ("NSEntity", entity.into()),
        ("_P", integer(bits(property))),
    ]);
    for (is_set, key) in [
        (property.is_optional, "NSIsOptional"),
        (property.is_transient, "NSIsTransient"),
        (property.spotlight.is_indexed, "NSIndexedBySpotlight"),
        (property.spotlight.has_files, "NSIsStoredInTruth"),
    ] {
        if is_set {
            fields.push((key, Plist::Boolean(true)));
        }
    }
    if let Some(modifier) = &property.hash_modifier {
        fields.push(("NSVersionHashModifier", archive.text(modifier).into()));
    }
    if !property.user_info.is_empty() {
        let user_info = archive.user_info(&property.user_info);
        fields.push(("NSUserInfo", user_info.into()));
    }
    archive.write(id, class, fields);
}

fn relationship_fields(
    archive: &mut Archive,
    model: &Model,
    places: &Places,
    relationship: &Relationship,
) -> Vec<(&'static str, Plist)> {
    let destination = relationship.destination;
    let destination_name = archive.text(&model.entities[destination].name);
    let inverse = relationship.inverse;
    let inverse_name = inverse.map_or(NOTHING, |(entity, property)| {
        archive.text(&model.entities[entity].properties[property].name)
    });
    let inverse = inverse.map_or(NOTHING, |(entity, it)| places.properties[entity][it]);
    let mut fields = vec![
        ("NSDestinationEntity", places.entities[destination].into()),
        ("_NSDestinationEntityName", destination_name.into()),
        ("NSInverseRelationship", inverse.into()),
        ("_NSInverseRelationshipName", inverse_name.into()),
        ("NSDeleteRule", integer(relationship.delete_rule)),
        ("NSMinCount", integer(relationship.least)),
        ("NSMaxCount", integer(relationship.most)),
    ];
    if relationship.is_ordered {
        fields.push(("NSIsOrdered", Plist::Boolean(true)));
    }
    fields
}

impl Archive {
    fn derivation(&mut self, d: &Derivation) -> Id {
        let (name, args, collection) = match d {
            Derivation::Path(key) => return self.compared(Some(key)),
            Derivation::Now => ("now", vec![], "NSMutableArray"),
            Derivation::Function(name, key) => (
                *name,
                vec![self.compared(Some(key))],
                if matches!(*name, "count:" | "sum:") {
                    "NSArray"
                } else {
                    "NSMutableArray"
                },
            ),
        };
        let args = self.list(collection, args);
        let selector = self.text(name);
        let class = self.text("_NSPredicateUtilities");
        let operand = self.object(
            "NSConstantValueExpression",
            vec![
                ("NSExpressionType", integer(0)),
                ("NSConstantValueClassName", class.into()),
            ],
        );
        self.object(
            "NSFunctionExpression",
            vec![
                ("NSExpressionType", integer(4)),
                ("NSSelectorName", selector.into()),
                ("NSOperand", operand.into()),
                ("NSArguments", args.into()),
            ],
        )
    }
    fn fetch(&mut self, request: &Fetch, places: &Places) -> Id {
        let predicate = request
            .predicate
            .as_ref()
            .map_or(NOTHING, |p| self.predicate(p));
        self.object(
            "NSFetchRequest",
            vec![
                ("NSEntity", places.entities[request.entity].into()),
                ("NSPredicate", predicate.into()),
                ("NSSortDescriptors", NOTHING.into()),
                ("NSValuesToFetch", NOTHING.into()),
                ("NSValuesToGroupBy", NOTHING.into()),
                ("NSHavingPredicate", NOTHING.into()),
                ("NSRelationshipKeyPathsForPrefetching", NOTHING.into()),
                ("NSHasFetchRequestFlags", Plist::Boolean(true)),
                ("NSFetchRequestFlags", integer(30)),
                ("NSResultType", integer(0)),
                ("NSAllocationType", integer(0)),
                ("NSFetchOffset", integer(0)),
                ("NSFetchLimit", integer(request.limit)),
                ("NSBatchSize", integer(request.batch)),
            ],
        )
    }
    fn variable(&mut self, name: &str) -> Id {
        let name = self.text(name);
        self.object(
            "NSVariableExpression",
            vec![
                ("NSExpressionType", integer(2)),
                ("NSVariable", name.into()),
            ],
        )
    }
    fn expression(&mut self, e: &Expression) -> Id {
        match e {
            Expression::Object => self.compared(None),
            Expression::Key(None, key) => self.compared(Some(key)),
            Expression::Key(Some(variable), key) => {
                let operand = self.variable(variable);
                self.key_path(key, operand, true)
            }
            Expression::Variable(v) => self.variable(v),
            Expression::Constant(v) => {
                let pair = match v {
                    Some(value) => ("NSConstantValue", self.value(value).into()),
                    None => ("NSConstantValueClassName", NOTHING.into()),
                };
                self.object(
                    "NSConstantValueExpression",
                    vec![("NSExpressionType", integer(0)), pair],
                )
            }
            Expression::Aggregate(items) => {
                let values = items.iter().map(|e| self.expression(e)).collect();
                let collection = self.list("NSMutableArray", values);
                self.object(
                    "NSAggregateExpression",
                    vec![
                        ("NSExpressionType", integer(14)),
                        ("NSCollection", collection.into()),
                    ],
                )
            }
        }
    }
    fn predicate(&mut self, p: &Predicate) -> Id {
        match p {
            Predicate::Constant(v) => self.object(
                if *v {
                    "NSTruePredicate"
                } else {
                    "NSFalsePredicate"
                },
                vec![],
            ),
            Predicate::Group(kind, items) => {
                let children = items.iter().map(|p| self.predicate(p)).collect();
                let predicates = self.list("NSArray", children);
                self.object(
                    "NSCompoundPredicate",
                    vec![
                        ("NSCompoundPredicateType", integer(*kind)),
                        ("NSSubpredicates", predicates.into()),
                    ],
                )
            }
            Predicate::Compare {
                left,
                right,
                kind,
                modifier,
                flags,
            } => {
                let left = self.expression(left);
                let right = self.expression(right);
                let mut fields = vec![
                    ("NSOperatorType", integer(*kind)),
                    ("NSModifier", integer(*modifier)),
                ];
                let class = match *kind {
                    0..=3 => {
                        fields.extend([
                            ("NSOptions", integer(*flags)),
                            ("NSVariant", integer(*kind)),
                        ]);
                        "NSComparisonPredicateOperator"
                    }
                    4 | 5 => {
                        fields.extend([
                            ("NSOptions", integer(*flags)),
                            ("NSNegate", Plist::Boolean(*kind == 5)),
                        ]);
                        "NSEqualityPredicateOperator"
                    }
                    6 => "NSMatchingPredicateOperator",
                    7 => "NSLikePredicateOperator",
                    8 | 9 => {
                        fields.push(("NSPosition", integer(*kind - 8)));
                        "NSSubstringPredicateOperator"
                    }
                    10 | 99 => "NSInPredicateOperator",
                    100 => "NSBetweenPredicateOperator",
                    _ => unreachable!(),
                };
                if matches!(*kind, 6..=10 | 99) {
                    fields.push(("NSFlags", integer(*flags)));
                }
                let operator = self.object(class, fields);
                self.object(
                    "NSComparisonPredicate",
                    vec![
                        ("NSLeftExpression", left.into()),
                        ("NSRightExpression", right.into()),
                        ("NSPredicateOperator", operator.into()),
                    ],
                )
            }
        }
    }
}
