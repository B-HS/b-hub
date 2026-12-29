//! Carries a formula out for one row.

use std::{cmp::Ordering, collections::HashMap, str::FromStr};

use chrono::{Datelike, Timelike};
use regex::Regex;
use uuid::Uuid;

use super::{
    Formula,
    date::{Clock, Unit},
    function::Function,
    parse::{Node, Part},
};
use crate::memo::source::{DateValue, Moment};

/// How many parts are worked out for one row, which takes a few milliseconds at most.
const MAX_STEPS: usize = 100_000;
/// How many bytes of text one part has at most.
const MAX_BYTES: usize = 100_000;
const MAX_PATTERN_SIZE: usize = 100_000;

/// What a part of a formula comes to.
#[derive(Clone, Debug, PartialEq)]
pub enum Fact {
    Nothing,
    Text(String),
    Number(f64),
    Flag(bool),
    Date(DateValue),
    /// The id of a person.
    Person(String),
    /// The id of a page.
    Page(String),
    List(Vec<Fact>),
}

/// Knows what the rows have. What is not known yet can be asked for again later.
pub trait Rows {
    fn value(&mut self, page_id: &str, property_id: Uuid) -> Fact;
    fn title(&mut self, page_id: &str) -> String;
    /// The name of a person, or the address for `email`.
    fn person(&mut self, id: &str, wants_address: bool) -> String;
}

/// One formula at work.
pub struct Run<'a, R> {
    rows: &'a mut R,
    clock: Clock,
    page_id: &'a str,
    names: Vec<(String, Fact)>,
    steps: usize,
    patterns: HashMap<String, Option<Regex>>,
}

impl Fact {
    fn is_true(&self) -> bool {
        match self {
            Self::Flag(is_true) => *is_true,
            fact => !fact.is_empty(),
        }
    }

    fn is_empty(&self) -> bool {
        match self {
            Self::Nothing => true,
            Self::Text(text) => text.is_empty(),
            Self::Number(number) => *number == 0.0,
            Self::Flag(is_true) => !is_true,
            Self::List(items) => items.is_empty(),
            Self::Date(_) | Self::Person(_) | Self::Page(_) => false,
        }
    }

    fn into_items(self) -> Vec<Self> {
        match self {
            Self::List(items) => items,
            Self::Nothing => Vec::new(),
            fact => vec![fact],
        }
    }
}

fn number(number: f64) -> Fact {
    if number.is_finite() { Fact::Number(number) } else { Fact::Nothing }
}

/// Numbers count from zero, and negative ones from the end.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    reason = "it stays between zero and the length"
)]
fn place(number: f64, length: usize) -> usize {
    let length = length as f64;
    let place = if number < 0.0 { length + number } else { number };
    place.clamp(0.0, length) as usize
}

#[expect(clippy::cast_precision_loss, reason = "no text or list is that long")]
fn count(count: usize) -> Fact {
    Fact::Number(count as f64)
}

fn of_flat(number: impl Into<f64>) -> Fact {
    Fact::Number(number.into())
}

/// Rounds a half up, as everybody does by hand.
fn round(value: f64, digits: f64) -> f64 {
    let scale = 10_f64.powf(digits.trunc().clamp(-15.0, 15.0));
    let scaled = value * scale;
    // 1.005 is a little less than it looks.
    (scaled + scaled.abs() * f64::EPSILON + 0.5).floor() / scale
}

fn with_commas(number: f64, digits: Option<f64>) -> String {
    #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "it is between 0 and 10")]
    let written = digits.map_or_else(
        || number.abs().to_string(),
        |digits| format!("{:.*}", digits.clamp(0.0, 10.0) as usize, round(number, digits).abs()),
    );
    let (whole, fraction) = written
        .split_once('.')
        .map_or((&*written, None), |(whole, fraction)| (whole, Some(fraction)));
    let mut grouped = String::new();
    for (index, digit) in whole.chars().enumerate() {
        if index > 0 && (whole.len() - index).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    let sign = if number < 0.0 { "-" } else { "" };
    fraction.map_or_else(|| format!("{sign}{grouped}"), |fraction| format!("{sign}{grouped}.{fraction}"))
}

fn format_number(number: f64, format: &str, digits: Option<f64>) -> Option<String> {
    Some(match format {
        "commas" | "number_with_commas" | "comma" => with_commas(number, digits),
        "percent" => with_commas(number * 100.0, digits) + "%",
        "won" => format!("₩{}", with_commas(number, digits)),
        "dollar" => format!("${}", with_commas(number, digits.or(Some(2.0)))),
        "euro" => format!("€{}", with_commas(number, digits.or(Some(2.0)))),
        "pound" => format!("£{}", with_commas(number, digits.or(Some(2.0)))),
        "yen" | "yuan" => format!("¥{}", with_commas(number, digits)),
        "number" | "plain" => digits.map_or_else(|| number.to_string(), |digits| round(number, digits).to_string()),
        _ => return None,
    })
}

/// Everything here answers `None` when it has become too much, which ends the whole formula.
impl<'a, R: Rows> Run<'a, R> {
    pub fn new(rows: &'a mut R, clock: Clock, page_id: &'a str) -> Self {
        Self {
            rows,
            clock,
            page_id,
            names: Vec::new(),
            steps: 0,
            patterns: HashMap::new(),
        }
    }

    pub fn carry_out(mut self, formula: &Formula) -> Fact {
        self.work_out(&formula.node).unwrap_or(Fact::Nothing)
    }

    fn step(&mut self, count: usize) -> Option<()> {
        self.steps += count;
        (self.steps <= MAX_STEPS).then_some(())
    }

    fn text(&mut self, text: String) -> Option<Fact> {
        self.step(text.len() / 100)?;
        (text.len() <= MAX_BYTES).then_some(Fact::Text(text))
    }

    /// What somebody would read.
    pub fn write(&mut self, fact: &Fact) -> String {
        match fact {
            Fact::Nothing => String::new(),
            Fact::Text(text) => text.clone(),
            Fact::Number(number) => number.to_string(),
            Fact::Flag(is_true) => is_true.to_string(),
            Fact::Date(date) => self.clock.write(date),
            Fact::Person(id) => self.rows.person(id, false),
            Fact::Page(id) => self.rows.title(id),
            Fact::List(items) => items.iter().map(|item| self.write(item)).collect::<Vec<_>>().join(", "),
        }
    }

    fn work_out(&mut self, node: &Node) -> Option<Fact> {
        self.step(1)?;
        match &node.part {
            Part::Text(text) => Some(Fact::Text(text.clone())),
            Part::Number(number) => Some(Fact::Number(*number)),
            Part::Flag(is_true) => Some(Fact::Flag(*is_true)),
            Part::List(nodes) => nodes.iter().map(|node| self.work_out(node)).collect::<Option<_>>().map(Fact::List),
            Part::Name(name) => {
                let known = self.names.iter().rev().find(|(known, _)| known == name);
                Some(known.map_or(Fact::Nothing, |(_, fact)| fact.clone()))
            }
            Part::Property { of, id, .. } => {
                let page = match of {
                    None => return Some(self.rows.value(self.page_id, *id)),
                    Some(of) => self.work_out(of)?,
                };
                Some(if let Fact::Page(page_id) = page {
                    self.rows.value(&page_id, *id)
                } else {
                    Fact::Nothing
                })
            }
            Part::Let(named, result) => {
                for (name, node) in named {
                    let fact = self.work_out(node)?;
                    self.names.push((name.clone(), fact));
                }
                let result = self.work_out(result);
                self.names.truncate(self.names.len() - named.len());
                result
            }
            Part::Call(function, nodes) => self.call(*function, nodes),
        }
    }

    fn call(&mut self, function: Function, nodes: &[Node]) -> Option<Fact> {
        // These look only at the parts that count.
        match function {
            Function::If => {
                let is_true = self.work_out(&nodes[0])?.is_true();
                let chosen = if is_true { nodes.get(1) } else { nodes.get(2) };
                return chosen.map_or(Some(Fact::Nothing), |node| self.work_out(node));
            }
            Function::Ifs => {
                for pair in nodes.chunks(2) {
                    match pair {
                        [condition, result] if self.work_out(condition)?.is_true() => return self.work_out(result),
                        [otherwise] => return self.work_out(otherwise),
                        _ => {}
                    }
                }
                return Some(Fact::Nothing);
            }
            Function::And | Function::Or => {
                let ends_with = function == Function::Or;
                for node in nodes {
                    if self.work_out(node)?.is_true() == ends_with {
                        return Some(Fact::Flag(ends_with));
                    }
                }
                return Some(Fact::Flag(!ends_with));
            }
            _ if function.is_for_each() => return self.for_each(function, nodes),
            _ => {}
        }
        let facts = nodes.iter().map(|node| self.work_out(node)).collect::<Option<Vec<_>>>()?;
        self.of_logic(function, &facts)
            .or_else(|| self.of_texts(function, &facts))
            .or_else(|| self.of_numbers(function, &facts))
            .or_else(|| self.of_dates(function, &facts))
            .or_else(|| self.of_lists(function, facts))
            .unwrap_or(Some(Fact::Nothing))
    }

    /// Looks at the second part again for each item of a list.
    fn for_each(&mut self, function: Function, nodes: &[Node]) -> Option<Fact> {
        let items = self.work_out(&nodes[0])?.into_items();
        self.step(items.len())?;
        let mut results = Vec::with_capacity(items.len());
        for (index, item) in items.iter().enumerate() {
            let Some(node) = nodes.get(1) else {
                results.push(item.clone());
                continue;
            };
            self.names.push(("current".to_owned(), item.clone()));
            self.names.push(("index".to_owned(), count(index)));
            let result = self.work_out(node)?;
            self.names.truncate(self.names.len() - 2);
            let is_enough = match function {
                Function::Find | Function::FindIndex | Function::Some => result.is_true(),
                Function::Every => !result.is_true(),
                _ => false,
            };
            results.push(result);
            if is_enough {
                break;
            }
        }
        // The last one that was looked at ended the search, unless nothing did.
        let last = results.len().checked_sub(1).filter(|last| results[*last].is_true());
        Some(match function {
            Function::Map => Fact::List(results),
            Function::Filter => {
                let kept = items.into_iter().zip(results).filter(|(_, result)| result.is_true());
                Fact::List(kept.map(|(item, _)| item).collect())
            }
            Function::Find => last.and_then(|place| items.into_iter().nth(place)).unwrap_or(Fact::Nothing),
            Function::FindIndex => last.map_or(Fact::Number(-1.0), count),
            Function::Some => Fact::Flag(last.is_some()),
            Function::Every => Fact::Flag(results.iter().all(Fact::is_true)),
            _ => {
                let mut keyed: Vec<_> = items.into_iter().zip(results).collect();
                keyed.sort_by(|(_, one), (_, other)| self.compare(one, other).unwrap_or(Ordering::Equal));
                Fact::List(keyed.into_iter().map(|(item, _)| item).collect())
            }
        })
    }

    fn compare(&self, one: &Fact, other: &Fact) -> Option<Ordering> {
        match (one, other) {
            (Fact::Number(one), Fact::Number(other)) => one.partial_cmp(other),
            (Fact::Text(one), Fact::Text(other)) => Some(one.cmp(other)),
            (Fact::Flag(one), Fact::Flag(other)) => Some(one.cmp(other)),
            (Fact::Date(one), Fact::Date(other)) => Some(self.clock.instant(one.from).cmp(&self.clock.instant(other.from))),
            // Nothing comes last.
            (Fact::Nothing, Fact::Nothing) => Some(Ordering::Equal),
            (Fact::Nothing, _) => Some(Ordering::Greater),
            (_, Fact::Nothing) => Some(Ordering::Less),
            _ => None,
        }
    }

    fn is_same(&self, one: &Fact, other: &Fact) -> bool {
        let end = |date: &DateValue| date.to.map(|to| self.clock.instant(to));
        match (one, other) {
            (Fact::Date(one), Fact::Date(other)) => {
                self.clock.instant(one.from) == self.clock.instant(other.from) && end(one) == end(other)
            }
            // An empty text and an empty list say as much as nothing. Zero says something.
            (Fact::Nothing, fact) | (fact, Fact::Nothing) => !matches!(fact, Fact::Number(_) | Fact::Flag(_)) && fact.is_empty(),
            (one, other) => one == other,
        }
    }

    /// The answers of these four are `None` for functions of another kind, and `Some(None)` when it has become too much.
    #[expect(clippy::option_option, reason = "both say something else")]
    fn of_logic(&mut self, function: Function, facts: &[Fact]) -> Option<Option<Fact>> {
        let compare = |is_right: fn(Ordering) -> bool| {
            let has_both = !matches!(facts, [Fact::Nothing, _] | [_, Fact::Nothing]);
            has_both && self.compare(&facts[0], &facts[1]).is_some_and(is_right)
        };
        let is_true = match function {
            Function::Not => !facts[0].is_true(),
            Function::Empty => facts[0].is_empty(),
            Function::Equal => self.is_same(&facts[0], &facts[1]),
            Function::Unequal => !self.is_same(&facts[0], &facts[1]),
            Function::Above => compare(Ordering::is_gt),
            Function::AtLeast => compare(Ordering::is_ge),
            Function::Below => compare(Ordering::is_lt),
            Function::AtMost => compare(Ordering::is_le),
            Function::Includes => facts[0].clone().into_items().iter().any(|item| self.is_same(item, &facts[1])),
            _ => return None,
        };
        Some(Some(Fact::Flag(is_true)))
    }

    fn pattern(&mut self, pattern: &str) -> Option<Regex> {
        let read = || regex::RegexBuilder::new(pattern).size_limit(MAX_PATTERN_SIZE).build().ok();
        self.patterns.entry(pattern.to_owned()).or_insert_with(read).clone()
    }

    #[expect(clippy::option_option, reason = "both say something else")]
    fn of_texts(&mut self, function: Function, facts: &[Fact]) -> Option<Option<Fact>> {
        let mut texts = facts.iter().map(|fact| self.write(fact)).collect::<Vec<_>>().into_iter();
        let mut next = || texts.next().unwrap_or_default();
        let at = |index: usize| {
            if let Some(Fact::Number(number)) = facts.get(index) {
                Some(*number)
            } else {
                None
            }
        };
        let text = match function {
            Function::Contains => {
                let (text, part) = (next(), next());
                return Some(Some(Fact::Flag(text.contains(&part))));
            }
            Function::Length if !matches!(facts[0], Fact::List(_)) => return Some(Some(count(next().chars().count()))),
            Function::Substring => {
                let text = next();
                let length = text.chars().count();
                let from = place(at(1).unwrap_or(0.0).max(0.0), length);
                let to = at(2).map_or(length, |to| place(to.max(0.0), length));
                text.chars().take(to).skip(from).collect()
            }
            Function::Test | Function::Match | Function::Replace | Function::ReplaceAll => {
                let (text, pattern) = (next(), next());
                if self.step(text.len() / 100 + 10).is_none() {
                    return Some(None);
                }
                let Some(pattern) = self.pattern(&pattern) else {
                    return Some(Some(Fact::Nothing));
                };
                match function {
                    Function::Test => return Some(Some(Fact::Flag(pattern.is_match(&text)))),
                    Function::Match => {
                        let found = pattern.find_iter(&text).map(|found| Fact::Text(found.as_str().to_owned()));
                        return Some(Some(Fact::List(found.take(MAX_STEPS).collect())));
                    }
                    _ => {
                        let limit = usize::from(function == Function::Replace);
                        // A letter behind the number of a group does not belong to it.
                        let numbers = Regex::from_str(r"\$(\d+)").ok()?;
                        let new = next();
                        let new = numbers.replace_all(&new, "$${${1}}");
                        pattern.replacen(&text, limit, &*new).into_owned()
                    }
                }
            }
            Function::Lower => next().to_lowercase(),
            Function::Upper => next().to_uppercase(),
            Function::Trim => next().trim().to_owned(),
            Function::Repeat => {
                let text = next();
                let count = place(at(1).unwrap_or(0.0).max(0.0), MAX_BYTES);
                if text.len().saturating_mul(count) > MAX_BYTES {
                    return Some(None);
                }
                text.repeat(count)
            }
            Function::PadStart | Function::PadEnd => {
                let text = next();
                let missing = place(at(1).unwrap_or(0.0).max(0.0), MAX_BYTES).saturating_sub(text.chars().count());
                next();
                let padding: String = next().chars().cycle().take(missing).collect();
                if function == Function::PadStart {
                    padding + &text
                } else {
                    text + &padding
                }
            }
            // Only clients could show how a text looks, and this is one without looks.
            Function::Link | Function::Style | Function::Unstyle | Function::Format | Function::Name => next(),
            Function::FormatNumber => {
                let written = at(0).and_then(|number| format_number(number, &texts.nth(1).unwrap_or_default(), at(2)));
                return Some(written.map_or(Some(Fact::Nothing), |text| self.text(text)));
            }
            Function::Add if !facts.iter().all(|fact| matches!(fact, Fact::Number(_) | Fact::Nothing)) => next() + &next(),
            Function::Email => {
                let Some(Fact::Person(id)) = facts.first() else {
                    return Some(Some(Fact::Nothing));
                };
                self.rows.person(id, true)
            }
            Function::Id => match facts.first() {
                None => self.page_id.to_owned(),
                Some(Fact::Page(id)) => id.clone(),
                Some(_) => return Some(Some(Fact::Nothing)),
            },
            Function::Join => {
                let separator = facts.get(1).map_or(", ".to_owned(), |fact| self.write(fact));
                let items: Vec<_> = facts[0].clone().into_items().iter().map(|item| self.write(item)).collect();
                items.join(&separator)
            }
            Function::Split => {
                let text = next();
                let separator = facts.get(1).map_or(",".to_owned(), |fact| self.write(fact));
                let parts = text.split(&*separator).map(|part| Fact::Text(part.to_owned()));
                return Some(Some(Fact::List(parts.collect())));
            }
            _ => return None,
        };
        Some(self.text(text))
    }

    #[expect(clippy::option_option, reason = "both say something else")]
    fn of_numbers(&mut self, function: Function, facts: &[Fact]) -> Option<Option<Fact>> {
        let of = |fact: Option<&Fact>| {
            if let Some(Fact::Number(number)) = fact {
                Some(*number)
            } else {
                None
            }
        };
        // Nothing counts as zero, unless there is nothing at all.
        let two = |work: fn(f64, f64) -> f64| {
            if facts.iter().all(|fact| *fact == Fact::Nothing) {
                Fact::Nothing
            } else {
                number(work(of(facts.first()).unwrap_or(0.0), of(facts.get(1)).unwrap_or(0.0)))
            }
        };
        let one = |work: fn(f64) -> f64| of(facts.first()).map_or(Fact::Nothing, |value| number(work(value)));
        let many = || {
            let mut numbers: Vec<_> = facts
                .iter()
                .cloned()
                .flat_map(Fact::into_items)
                .filter_map(|fact| of(Some(&fact)))
                .collect();
            numbers.sort_by(f64::total_cmp);
            numbers
        };
        let of_many = |work: fn(&[f64]) -> f64| {
            let numbers = many();
            if numbers.is_empty() {
                Fact::Nothing
            } else {
                number(work(&numbers))
            }
        };
        #[expect(clippy::cast_precision_loss, reason = "no list is that long")]
        let mean = |numbers: &[f64]| numbers.iter().sum::<f64>() / numbers.len() as f64;
        Some(Some(match function {
            Function::Add => two(|one, other| one + other),
            Function::Subtract => two(|one, other| one - other),
            Function::Multiply => two(|one, other| one * other),
            Function::Divide => two(|one, other| one / other),
            Function::Mod => two(|one, other| one % other),
            Function::Pow => two(f64::powf),
            Function::Negate => one(|value| -value),
            Function::Abs => one(f64::abs),
            Function::Ceil => one(f64::ceil),
            Function::Floor => one(f64::floor),
            Function::Sqrt => one(f64::sqrt),
            Function::Cbrt => one(f64::cbrt),
            Function::Exp => one(f64::exp),
            Function::Ln => one(f64::ln),
            Function::Log10 => one(f64::log10),
            Function::Log2 => one(f64::log2),
            Function::Sign => one(|value| if value == 0.0 { 0.0 } else { value.signum() }),
            Function::Round => {
                let digits = of(facts.get(1)).unwrap_or(0.0);
                of(facts.first()).map_or(Fact::Nothing, |value| number(round(value, digits)))
            }
            Function::Min => of_many(|numbers| numbers[0]),
            Function::Max => of_many(|numbers| numbers[numbers.len() - 1]),
            Function::Sum => number(many().iter().sum()),
            Function::Mean => of_many(mean),
            Function::Median => of_many(|numbers| {
                let middle = numbers.len() / 2;
                if numbers.len().is_multiple_of(2) {
                    f64::midpoint(numbers[middle - 1], numbers[middle])
                } else {
                    numbers[middle]
                }
            }),
            Function::Pi => Fact::Number(std::f64::consts::PI),
            Function::E => Fact::Number(std::f64::consts::E),
            Function::ToNumber => match &facts[0] {
                Fact::Number(value) => Fact::Number(*value),
                Fact::Flag(is_true) => of_flat(u8::from(*is_true)),
                Fact::Date(date) => self.timestamp(date.from),
                fact => {
                    let text = self.write(fact).replace(',', "");
                    text.trim().parse().map_or(Fact::Nothing, number)
                }
            },
            _ => return None,
        }))
    }

    fn timestamp(&self, moment: Moment) -> Fact {
        #[expect(clippy::cast_precision_loss, reason = "the years of a timestamp are checked")]
        Fact::Number(self.clock.instant(moment) as f64)
    }

    #[expect(clippy::option_option, reason = "both say something else")]
    fn of_dates(&mut self, function: Function, facts: &[Fact]) -> Option<Option<Fact>> {
        let date = |index: usize| {
            if let Some(Fact::Date(date)) = facts.get(index) {
                Some(date)
            } else {
                None
            }
        };
        let at = |from: Option<Moment>| {
            from.map_or(Fact::Nothing, |from| {
                Fact::Date(DateValue {
                    from,
                    to: None,
                    time_zone: None,
                    reminder: None,
                })
            })
        };
        let unit = facts.get(2).map(|fact| self.write(fact)).and_then(|name| Unit::read(&name));
        let clock = self.clock;
        let part = |read: fn(chrono::NaiveDateTime) -> u32| date(0).map_or(Fact::Nothing, |date| of_flat(read(clock.local(date.from))));
        Some(Some(match function {
            Function::Now => at(Some(self.clock.now())),
            Function::Today => at(Some(self.clock.today())),
            Function::Minute => part(|local| local.minute()),
            Function::Hour => part(|local| local.hour()),
            Function::Day => part(|local| local.weekday().number_from_monday()),
            Function::Date => part(|local| local.day()),
            Function::Week => part(|local| local.iso_week().week()),
            Function::Month => part(|local| local.month()),
            Function::Year => date(0).map_or(Fact::Nothing, |date| of_flat(self.clock.local(date.from).year())),
            Function::DateAdd | Function::DateSubtract => {
                let (Some(date), Some(Fact::Number(number)), Some(unit)) = (date(0), facts.get(1), unit) else {
                    return Some(Some(Fact::Nothing));
                };
                #[expect(clippy::cast_possible_truncation, reason = "dates that are too far away are refused")]
                let number = if function == Function::DateAdd { *number } else { -number } as i64;
                let shift = |moment| self.clock.add(moment, number, unit);
                match (shift(date.from), date.to.map(shift)) {
                    (Some(from), None | Some(Some(_))) => Fact::Date(DateValue {
                        from,
                        to: date.to.and_then(shift),
                        time_zone: date.time_zone.clone(),
                        reminder: None,
                    }),
                    _ => Fact::Nothing,
                }
            }
            Function::DateBetween => match (date(0), date(1), unit) {
                (Some(one), Some(other), Some(unit)) => {
                    #[expect(clippy::cast_precision_loss, reason = "the years of a timestamp are checked")]
                    let count = self.clock.between(one.from, other.from, unit) as f64;
                    Fact::Number(count)
                }
                _ => Fact::Nothing,
            },
            Function::DateRange => match (date(0), date(1)) {
                (Some(one), Some(other)) => self.range(one.from, other.to.unwrap_or(other.from)),
                _ => Fact::Nothing,
            },
            Function::DateStart => at(date(0).map(|date| date.from)),
            Function::DateEnd => at(date(0).map(|date| date.to.unwrap_or(date.from))),
            Function::Timestamp => date(0).map_or(Fact::Nothing, |date| self.timestamp(date.from)),
            Function::FromTimestamp => {
                let millis = if let Some(Fact::Number(millis)) = facts.first() {
                    Some(*millis)
                } else {
                    None
                };
                at(millis.and_then(Clock::from_millis))
            }
            Function::FormatDate => {
                let Some(date) = date(0) else { return Some(Some(Fact::Nothing)) };
                let pattern = self.write(&facts[1]);
                let text = self.clock.format(date.from, &pattern);
                return Some(self.text(text));
            }
            Function::ParseDate => {
                let text = self.write(&facts[0]);
                at(self.clock.parse(&text))
            }
            _ => return None,
        }))
    }

    /// Both ends are days, or both are moments.
    fn range(&self, one: Moment, other: Moment) -> Fact {
        let as_time = |moment| Clock::from_millis(self.millis(moment));
        let (from, to) = match (one, other) {
            (Moment::Day(_), Moment::Day(_)) | (Moment::Time(_), Moment::Time(_)) => (Some(one), Some(other)),
            _ => (as_time(one), as_time(other)),
        };
        match (from, to) {
            (Some(from), Some(to)) if self.clock.instant(from) <= self.clock.instant(to) => Fact::Date(DateValue {
                from,
                to: Some(to),
                time_zone: None,
                reminder: None,
            }),
            _ => Fact::Nothing,
        }
    }

    #[expect(clippy::cast_precision_loss, reason = "the years of a timestamp are checked")]
    fn millis(&self, moment: Moment) -> f64 {
        self.clock.instant(moment) as f64
    }

    #[expect(clippy::option_option, reason = "both say something else")]
    fn of_lists(&mut self, function: Function, facts: Vec<Fact>) -> Option<Option<Fact>> {
        let mut facts = facts.into_iter();
        let mut items = facts.next().unwrap_or(Fact::Nothing).into_items();
        if self.step(items.len()).is_none() {
            return Some(None);
        }
        let at = |fact: Option<Fact>| {
            if let Some(Fact::Number(number)) = fact {
                Some(number)
            } else {
                None
            }
        };
        let found = match function {
            Function::Length | Function::Count => count(items.len()),
            Function::First => items.into_iter().next().unwrap_or(Fact::Nothing),
            Function::Last => items.pop().unwrap_or(Fact::Nothing),
            Function::At => {
                let place = at(facts.next()).map(|number| place(number, items.len()));
                place.and_then(|place| items.into_iter().nth(place)).unwrap_or(Fact::Nothing)
            }
            Function::Slice => {
                let from = place(at(facts.next()).unwrap_or(0.0), items.len());
                let to = at(facts.next()).map_or(items.len(), |to| place(to, items.len()));
                items.truncate(to);
                Fact::List(items.into_iter().skip(from).collect())
            }
            Function::Concat => {
                items.extend(facts.flat_map(Fact::into_items));
                Fact::List(items)
            }
            Function::Reverse => {
                items.reverse();
                Fact::List(items)
            }
            Function::Unique => {
                let mut unique: Vec<Fact> = Vec::new();
                for item in items {
                    // A long list is compared with itself.
                    if self.step(unique.len() / 10).is_none() {
                        return Some(None);
                    }
                    if !unique.iter().any(|known| self.is_same(known, &item)) {
                        unique.push(item);
                    }
                }
                Fact::List(unique)
            }
            Function::Flat => Fact::List(items.into_iter().flat_map(Fact::into_items).collect()),
            _ => return None,
        };
        Some(Some(found))
    }
}
