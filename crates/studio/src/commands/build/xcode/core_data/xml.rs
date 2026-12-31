use quick_xml::{Reader, events::Event};
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
};

#[derive(Default)]
pub(super) struct Element {
    pub name: String,
    pub attributes: BTreeMap<String, String>,
    pub children: Vec<Element>,
    read: RefCell<BTreeSet<String>>,
}

impl Element {
    pub fn attribute(&self, name: &str) -> Option<&str> {
        let (key, value) = self.attributes.get_key_value(name)?;
        self.read.borrow_mut().insert(key.clone());
        Some(value)
    }
    pub fn unasked(&self) -> impl Iterator<Item = &str> {
        self.attributes
            .keys()
            .filter(|key| !self.read.borrow().contains(*key))
            .map(String::as_str)
    }
    pub fn children_named<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Element> {
        self.children.iter().filter(move |child| child.name == name)
    }
}

pub(super) fn parse(text: &str) -> Result<Element, String> {
    let mut reader = Reader::from_str(text);
    reader.config_mut().expand_empty_elements = true;
    let mut stack = vec![Element::default()];
    loop {
        match reader.read_event().map_err(|e| e.to_string())? {
            Event::Start(tag) => {
                if stack.len() > 128 {
                    return Err("Core Data XML nesting exceeds 128 levels".into());
                }
                let mut elem = Element {
                    name: reader
                        .decoder()
                        .decode(tag.name().as_ref())
                        .map_err(|e| e.to_string())?
                        .into_owned(),
                    ..Default::default()
                };
                for attr in tag.attributes() {
                    let attr = attr.map_err(|e| e.to_string())?;
                    let key = reader
                        .decoder()
                        .decode(attr.key.as_ref())
                        .map_err(|e| e.to_string())?
                        .into_owned();
                    let value = attr
                        .decode_and_unescape_value(reader.decoder())
                        .map_err(|e| e.to_string())?;
                    elem.attributes.insert(key, value.into_owned());
                }
                stack.push(elem);
            }
            Event::End(_) => {
                let elem = stack.pop().ok_or("Unexpected closing element")?;
                stack.last_mut().ok_or("Missing root")?.children.push(elem);
            }
            Event::Decl(_) | Event::Comment(_) | Event::PI(_) => (),
            Event::Text(t) if t.iter().all(u8::is_ascii_whitespace) => (),
            Event::Eof => break,
            _ => return Err("Unexpected content in Core Data XML".into()),
        }
    }
    if stack.len() != 1 || stack[0].children.len() != 1 {
        return Err("Expected one complete Core Data model".into());
    }
    Ok(stack[0].children.remove(0))
}
