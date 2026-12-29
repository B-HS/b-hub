//! Formulas. They are read as a tree, checked against the properties that they name, and carried out for one row after the other.

mod date;
mod function;
mod parse;
mod run;

use std::borrow::Cow;

use serde_json::json;
use uuid::Uuid;

use function::{Function, Want};
use parse::{Node, Part, parse};

pub use date::Clock;
pub use run::{Fact, Rows, Run};

/// What is wrong with a formula.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mistake {
    pub message: Cow<'static, str>,
    /// The byte at which it is.
    at: usize,
}

/// What a formula or a part of it comes to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Only known when it is carried out.
    Anything,
    Nothing,
    Text,
    Number,
    Checkbox,
    Date,
    Person,
    /// A row of the source with this name.
    Page(String),
    List(Box<Kind>),
}

/// Why nobody can read a property here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gap {
    Missing,
    /// It is worked out from the formula itself.
    Circular,
    TooDeep,
    /// Its own formula has a mistake.
    Broken,
}

/// Knows the properties of sources.
pub trait Schema {
    /// Finds a property by its name or its id.
    fn property(&self, source_id: &str, name: &str) -> Result<(Uuid, Kind), Gap>;
}

/// A formula that fits its source.
#[derive(Clone, Debug)]
pub struct Formula {
    node: Node,
    pub kind: Kind,
    /// Every property that it reads, of its own source and of others.
    pub properties: Vec<Uuid>,
    /// The same with the ids of the properties instead of their names, which may change.
    pub text: String,
}

struct Checker<'a, S> {
    schema: &'a S,
    source_id: &'a str,
    names: Vec<(String, Kind)>,
    /// Where names stand, and what they mean.
    found: Vec<(usize, usize, Uuid)>,
}

impl Mistake {
    fn new(message: &'static str, at: usize) -> Self {
        Self {
            message: Cow::Borrowed(message),
            at,
        }
    }

    fn owned(message: String, at: usize) -> Self {
        Self {
            message: Cow::Owned(message),
            at,
        }
    }

    /// Where it is, as browsers count letters.
    pub fn place(&self, text: &str) -> usize {
        text[..self.at.min(text.len())].encode_utf16().count()
    }
}

impl Gap {
    fn explain(self, name: &str, at: usize) -> Mistake {
        let message = match self {
            Self::Missing => format!("{name} 이라는 속성이 없습니다"),
            Self::Circular => format!("{name} 이 이 수식으로 계산됩니다"),
            Self::TooDeep => "수식이 다른 수식을 너무 깊이 읽습니다".to_owned(),
            Self::Broken => format!("{name} 의 수식이 틀렸습니다"),
        };
        Mistake::owned(message, at)
    }
}

impl Kind {
    pub fn to_json(&self) -> serde_json::Value {
        match self {
            Self::Anything => json!({ "type": "anything" }),
            Self::Nothing => json!({ "type": "nothing" }),
            Self::Text => json!({ "type": "text" }),
            Self::Number => json!({ "type": "number" }),
            Self::Checkbox => json!({ "type": "checkbox" }),
            Self::Date => json!({ "type": "date" }),
            Self::Person => json!({ "type": "person" }),
            Self::Page(source_id) => json!({ "type": "page", "sourceId": source_id }),
            Self::List(item) => json!({ "type": "list", "items": item.to_json() }),
        }
    }

    fn is_number(&self) -> bool {
        matches!(self, Self::Number | Self::Nothing)
    }

    /// Something that is one or the other.
    fn or(self, other: Self) -> Self {
        match (self, other) {
            (Self::Nothing, kind) | (kind, Self::Nothing) => kind,
            (Self::List(one), Self::List(other)) => Self::List(Box::new(one.or(*other))),
            (one, other) if one == other => one,
            _ => Self::Anything,
        }
    }

    /// What is in the list. Something that is no list is one of itself.
    fn item(self) -> Self {
        if let Self::List(item) = self { *item } else { self }
    }

    fn fits(&self, want: Want) -> bool {
        let wanted = match want {
            Want::Anything => return true,
            Want::Number => Self::Number,
            Want::Date => Self::Date,
            Want::Person => Self::Person,
            Want::Page => return matches!(self, Self::Page(_) | Self::Nothing | Self::Anything),
            Want::List => return matches!(self, Self::List(_) | Self::Nothing | Self::Anything),
        };
        matches!(self, Self::Nothing | Self::Anything) || *self == wanted
    }
}

impl Want {
    fn name(self) -> &'static str {
        match self {
            Self::Anything => "값",
            Self::Number => "숫자",
            Self::Date => "날짜",
            Self::Person => "사람",
            Self::Page => "페이지",
            Self::List => "목록",
        }
    }
}

impl<S: Schema> Checker<'_, S> {
    fn check(&mut self, node: &mut Node) -> Result<Kind, Mistake> {
        let at = node.at;
        Ok(match &mut node.part {
            Part::Text(_) => Kind::Text,
            Part::Number(_) => Kind::Number,
            Part::Flag(_) => Kind::Checkbox,
            Part::List(nodes) => {
                let mut item = Kind::Nothing;
                for node in nodes {
                    item = item.or(self.check(node)?);
                }
                Kind::List(Box::new(item))
            }
            Part::Name(name) => {
                let known = self.names.iter().rev().find(|(known, _)| known == name);
                let known = known.ok_or_else(|| Mistake::owned(format!("{name} 이 무엇인지 알 수 없습니다"), at))?;
                known.1.clone()
            }
            Part::Property { of, name, id, end } => {
                let source_id = match of {
                    None => self.source_id.to_owned(),
                    Some(of) => match self.check(of)? {
                        Kind::Page(source_id) => source_id,
                        Kind::List(_) => return Err(Mistake::new("목록의 속성은 map 으로 읽습니다", at)),
                        _ => return Err(Mistake::new("페이지의 속성만 읽을 수 있습니다", at)),
                    },
                };
                let known = self.schema.property(&source_id, name);
                let (known, kind) = known.map_err(|gap| gap.explain(name, at))?;
                *id = known;
                self.found.push((at, *end, known));
                kind
            }
            Part::Let(named, result) => {
                let count = named.len();
                for (name, node) in named {
                    let kind = self.check(node)?;
                    self.names.push((name.clone(), kind));
                }
                let kind = self.check(result)?;
                self.names.truncate(self.names.len() - count);
                kind
            }
            Part::Call(function, nodes) => self.check_call(*function, nodes)?,
        })
    }

    fn check_call(&mut self, function: Function, nodes: &mut [Node]) -> Result<Kind, Mistake> {
        let mut kinds = Vec::with_capacity(nodes.len());
        for (place, node) in nodes.iter_mut().enumerate() {
            let is_for_each = function.is_for_each() && place == 1;
            if is_for_each {
                let item = kinds.first().cloned().unwrap_or(Kind::Anything).item();
                self.names.push(("current".to_owned(), item));
                self.names.push(("index".to_owned(), Kind::Number));
            }
            let kind = self.check(node)?;
            if is_for_each {
                self.names.truncate(self.names.len() - 2);
            }
            let want = function.want(place);
            if !kind.fits(want) {
                return Err(Mistake::owned(format!("여기에는 {}가 와야 합니다", want.name()), node.at));
            }
            kinds.push(kind);
        }
        Ok(function.kind(&kinds))
    }
}

impl Formula {
    pub fn read<S: Schema>(text: &str, source_id: &str, schema: &S) -> Result<Self, Mistake> {
        let mut node = parse(text)?;
        let mut checker = Checker {
            schema,
            source_id,
            names: Vec::new(),
            found: Vec::new(),
        };
        let kind = checker.check(&mut node)?;
        let mut found = checker.found;
        found.sort_unstable();
        let mut with_ids = text.to_owned();
        for (from, to, id) in found.iter().rev() {
            with_ids.replace_range(*from..*to, &format!("\"{id}\""));
        }
        let mut properties: Vec<_> = found.into_iter().map(|(_, _, id)| id).collect();
        properties.sort_unstable();
        properties.dedup();
        Ok(Self {
            node,
            kind,
            properties,
            text: with_ids,
        })
    }
}

#[cfg(test)]
mod tests;
