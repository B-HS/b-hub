//! Works out formulas and rollups. Nothing of it is stored, because everything that they read can change without them, even the time.
//!
//! A formula says itself which rows it wants to know about, so it runs with what is known, and once more as soon as the rest has been read.
//! Everything that is missing is read together, and most formulas need two or three rounds.

use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    sync::Arc,
};

use garde::Validate;
use serde::{Deserialize, Serialize};
use sqlx::{MySqlConnection, types::Json};
use uuid::Uuid;

use super::{
    Source,
    property::{Property, PropertyType, Rollup, Summary},
    row::Row,
    sources_among,
    value::{DateValue, Made, Moment, Value, Values, values_among},
};
use crate::{
    domain::Domain,
    error::{AppError, Result},
    heavy::{self, Lane},
    memo::{
        Memo,
        access::Role,
        filter::Calendar,
        formula::{self, Clock, Fact, Formula, Gap, Kind, Mistake, Rows, Run},
        page::Page,
    },
    time::Timestamp,
};

/// How many formulas and rollups one reads through the others.
const MAX_LEVELS: usize = 15;
/// More rounds than this only happen when a formula follows a long chain of rows.
const MAX_ROUNDS: usize = 40;
/// How many values one answer may read.
const MAX_FACTS: usize = 400_000;
/// How many rows are sorted or filtered by something that is worked out.
pub(super) const MAX_CALCULATED_ROWS: usize = 10_000;
/// More than this is done in the background.
const FEW: usize = 200;
const MAX_FORMULA_CHARS: usize = 10_000;

/// Every source that a calculation can reach, with its formulas read.
pub(super) struct Schema {
    sources: HashMap<String, Source>,
    works: HashMap<Uuid, Work>,
}

/// How something is worked out, and what it comes to.
struct Work {
    how: How,
    kind: Kind,
    /// How many others are read one after the other for it, with itself.
    level: usize,
}

enum How {
    Formula(Formula),
    Rollup(Rollup),
}

enum State {
    Reading,
    Broken,
    Read(Work),
}

/// Reads formulas, and first those that they read themselves.
struct Reader<'a> {
    sources: &'a HashMap<String, Source>,
    states: RefCell<HashMap<Uuid, State>>,
    level: Cell<usize>,
}

fn list(kind: Kind) -> Kind {
    Kind::List(Box::new(kind))
}

/// What is in a property that is not worked out.
fn stored_kind(property: &Property) -> Kind {
    match property.kind {
        PropertyType::Title
        | PropertyType::Text
        | PropertyType::Url
        | PropertyType::Email
        | PropertyType::Phone
        | PropertyType::Select
        | PropertyType::Status
        | PropertyType::UniqueId
        | PropertyType::Place
        | PropertyType::Button => Kind::Text,
        PropertyType::Number => Kind::Number,
        PropertyType::Checkbox | PropertyType::Verification => Kind::Checkbox,
        PropertyType::Date | PropertyType::CreatedTime | PropertyType::EditedTime => Kind::Date,
        PropertyType::CreatedBy | PropertyType::EditedBy => Kind::Person,
        PropertyType::MultiSelect | PropertyType::Files => list(Kind::Text),
        PropertyType::Person => list(Kind::Person),
        PropertyType::Relation => list(
            property
                .config
                .relation
                .map_or(Kind::Anything, |relation| Kind::Page(relation.source_id.to_string())),
        ),
        PropertyType::Rollup | PropertyType::Formula => Kind::Anything,
    }
}

impl Reader<'_> {
    fn kind(&self, source: &Source, property: &Property) -> std::result::Result<Kind, Gap> {
        if !property.kind.is_calculated() {
            return Ok(stored_kind(property));
        }
        let id: Uuid = property.id.parse().map_err(|_| Gap::Missing)?;
        match self.states.borrow().get(&id) {
            Some(State::Reading) => return Err(Gap::Circular),
            Some(State::Broken) => return Err(Gap::Broken),
            Some(State::Read(work)) => return Ok(work.kind.clone()),
            None => {}
        }
        if self.level.get() >= MAX_LEVELS {
            return Err(Gap::TooDeep);
        }
        self.states.borrow_mut().insert(id, State::Reading);
        self.level.set(self.level.get() + 1);
        let work = self.read(source, property);
        self.level.set(self.level.get() - 1);
        let kind = work.as_ref().map(|work| work.kind.clone());
        self.states.borrow_mut().insert(id, work.map_or(State::Broken, State::Read));
        kind.ok_or(Gap::Broken)
    }

    fn read(&self, source: &Source, property: &Property) -> Option<Work> {
        let (how, kind, reads) = if let Some(text) = &property.config.formula {
            let formula = Formula::read(&text.expression, &source.id, self).ok()?;
            let (kind, reads) = (formula.kind.clone(), formula.properties.clone());
            (How::Formula(formula), kind, reads)
        } else {
            let rollup = property.config.rollup?;
            let relation = source.property(rollup.relation_id).ok()?;
            let target = self.sources.get(&relation.config.relation?.source_id.to_string())?;
            let of = self.kind(target, target.property(rollup.property_id).ok()?).ok()?;
            let kind = match rollup.function {
                Summary::ShowOriginal | Summary::ShowUnique => match of {
                    Kind::List(item) => Kind::List(item),
                    kind => list(kind),
                },
                Summary::Calculate(function) if function.is_per_group() => return None,
                Summary::Calculate(function) if function.finds_dates() => Kind::Date,
                Summary::Calculate(_) => Kind::Number,
            };
            (How::Rollup(rollup), kind, vec![rollup.property_id])
        };
        let states = self.states.borrow();
        let levels = reads.iter().filter_map(|id| {
            if let Some(State::Read(work)) = states.get(id) {
                Some(work.level)
            } else {
                None
            }
        });
        let level = levels.max().unwrap_or(0) + 1;
        (level <= MAX_LEVELS).then_some(Work { how, kind, level })
    }
}

fn find<'a>(sources: &'a HashMap<String, Source>, source_id: &str, name: &str) -> std::result::Result<(&'a Source, &'a Property), Gap> {
    let source = sources.get(source_id).ok_or(Gap::Missing)?;
    let by_id = source.living().find(|property| property.id == name);
    let wanted = name.to_lowercase();
    let property = by_id.or_else(|| source.living().find(|property| property.name.to_lowercase() == wanted));
    Ok((source, property.ok_or(Gap::Missing)?))
}

impl formula::Schema for Reader<'_> {
    fn property(&self, source_id: &str, name: &str) -> std::result::Result<(Uuid, Kind), Gap> {
        let (source, property) = find(self.sources, source_id, name)?;
        Ok((property.id.parse().map_err(|_| Gap::Missing)?, self.kind(source, property)?))
    }
}

impl formula::Schema for Schema {
    fn property(&self, source_id: &str, name: &str) -> std::result::Result<(Uuid, Kind), Gap> {
        let (_, property) = find(&self.sources, source_id, name)?;
        let id = property.id.parse().map_err(|_| Gap::Missing)?;
        let kind = if property.kind.is_calculated() {
            self.works.get(&id).ok_or(Gap::Broken)?.kind.clone()
        } else {
            stored_kind(property)
        };
        Ok((id, kind))
    }
}

/// What conditions, sorts and groups take something for that is worked out.
fn seen_as(kind: &Kind) -> PropertyType {
    let is = |wanted: &Kind| *kind == *wanted || *kind == list(wanted.clone());
    match kind {
        Kind::Number => PropertyType::Number,
        Kind::Checkbox => PropertyType::Checkbox,
        Kind::Date => PropertyType::Date,
        Kind::Page(_) => PropertyType::Relation,
        Kind::List(item) if matches!(**item, Kind::Page(_)) => PropertyType::Relation,
        _ if is(&Kind::Person) => PropertyType::Person,
        _ => PropertyType::Text,
    }
}

impl Schema {
    /// Reads a source, and those that its relations lead to.
    pub(super) async fn around(connection: &mut MySqlConnection, space_id: &str, source: Source) -> Result<Self> {
        let mut sources = HashMap::new();
        let mut found = vec![source];
        while !found.is_empty() {
            let mut wanted = HashSet::new();
            for source in found {
                // Without a calculation, nobody looks at the rows on the other side.
                if !sources.is_empty() || source.living().any(|property| property.kind.is_calculated()) {
                    let targets = source.living().filter_map(|property| property.config.relation);
                    wanted.extend(targets.map(|target| target.source_id));
                }
                sources.insert(source.id.clone(), source);
            }
            wanted.retain(|id| !sources.contains_key(&id.to_string()));
            found = if wanted.is_empty() {
                Vec::new()
            } else {
                sources_among(connection, space_id, &wanted.into_iter().collect::<Vec<_>>()).await?
            };
        }
        Ok(Self::read(sources))
    }

    fn read(sources: HashMap<String, Source>) -> Self {
        let reader = Reader {
            sources: &sources,
            states: RefCell::default(),
            level: Cell::new(0),
        };
        for source in sources.values() {
            for property in source.living().filter(|property| property.kind.is_calculated()) {
                // One that was too deep below another may be fine by itself, and is read again then.
                let _ = reader.kind(source, property);
            }
        }
        let works = reader.states.into_inner().into_iter();
        let works = works.filter_map(|(id, state)| if let State::Read(work) = state { Some((id, work)) } else { None });
        Self {
            works: works.collect(),
            sources,
        }
    }

    /// Whether a property can be worked out. A formula comes back with ids instead of names.
    pub(super) fn checked(&self, property: &Property) -> std::result::Result<Option<String>, Gap> {
        let id: Uuid = property.id.parse().map_err(|_| Gap::Missing)?;
        match &self.works.get(&id).ok_or(Gap::Broken)?.how {
            How::Formula(formula) => Ok(Some(formula.text.clone())),
            How::Rollup(_) => Ok(None),
        }
    }

    fn find(&self, id: Uuid) -> Option<(&Source, &Property)> {
        self.sources.values().find_map(|source| Some((source, source.property(id).ok()?)))
    }

    /// The source as queries see it: with properties of the kind that they come to.
    fn seen(&self, source: &Source) -> Source {
        let mut source = source.clone();
        for property in &mut source.properties {
            let id: Uuid = property.id.parse().unwrap_or_default();
            property.is_made = property.kind.is_calculated() || property.mirror_of.is_some();
            if property.kind.is_calculated() {
                property.kind = self.works.get(&id).map_or(PropertyType::Text, |work| seen_as(&work.kind));
            }
        }
        source
    }
}

/// What is known of the rows so far.
#[derive(Default)]
struct Facts {
    values: HashMap<Uuid, HashMap<String, Fact>>,
    count: usize,
    titles: HashMap<String, String>,
    /// The name and the address of everybody.
    people: HashMap<String, (String, String)>,
    missing: HashSet<(Uuid, String)>,
    missing_titles: HashSet<String>,
    missing_people: HashSet<String>,
    /// Whether something was missing since somebody has set this to false.
    is_incomplete: bool,
}

impl Facts {
    fn get(&self, property_id: Uuid, page_id: &str) -> Option<&Fact> {
        self.values.get(&property_id)?.get(page_id)
    }

    fn insert(&mut self, property_id: Uuid, page_id: String, fact: Fact) {
        self.count += 1;
        self.values.entry(property_id).or_default().insert(page_id, fact);
    }
}

impl Rows for Facts {
    fn value(&mut self, page_id: &str, property_id: Uuid) -> Fact {
        if let Some(fact) = self.get(property_id, page_id) {
            return fact.clone();
        }
        self.missing.insert((property_id, page_id.to_owned()));
        self.is_incomplete = true;
        Fact::Nothing
    }

    fn title(&mut self, page_id: &str) -> String {
        if let Some(title) = self.titles.get(page_id) {
            return title.clone();
        }
        self.missing_titles.insert(page_id.to_owned());
        self.is_incomplete = true;
        String::new()
    }

    fn person(&mut self, id: &str, wants_address: bool) -> String {
        if let Some((name, address)) = self.people.get(id) {
            return if wants_address { address } else { name }.clone();
        }
        self.missing_people.insert(id.to_owned());
        self.is_incomplete = true;
        String::new()
    }
}

/// A property of a row that somebody wants to know.
type Wanted = (Uuid, String);

/// Works things out, and remembers what it has read for them.
pub(super) struct Calculator {
    schema: Arc<Schema>,
    calendar: Calendar,
    facts: Facts,
    /// Visitors never learn the address of somebody.
    shows_addresses: bool,
}

/// One line of the table that queries get with them. See [`Calculator::table`].
#[derive(Debug, Default, Serialize)]
pub(super) struct Line {
    page_id: String,
    property_id: Uuid,
    position: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    number: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    date_from: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    date_to: Option<String>,
    has_time: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    target_user_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    target_page_id: Option<String>,
}

fn clock(calendar: Calendar) -> Clock {
    Clock {
        zone: calendar.zone,
        now: calendar.now,
    }
}

/// How the database writes a moment.
fn written(time: Timestamp) -> String {
    time.utc().format("%Y-%m-%d %H:%M:%S%.3f").to_string()
}

fn summarize(schema: &Schema, rollup: Rollup, facts: &mut Facts, page_id: &str, calendar: Calendar) -> Fact {
    let Fact::List(targets) = facts.value(page_id, rollup.relation_id) else {
        return Fact::Nothing;
    };
    let targets = targets
        .into_iter()
        .filter_map(|target| if let Fact::Page(id) = target { Some(id) } else { None });
    let found: Vec<_> = targets.map(|id| facts.value(&id, rollup.property_id)).collect();
    let function = match rollup.function {
        Summary::Calculate(function) => function,
        Summary::ShowOriginal | Summary::ShowUnique => {
            let mut items = Vec::new();
            for item in found
                .into_iter()
                .flat_map(|fact| if let Fact::List(items) = fact { items } else { vec![fact] })
            {
                let is_new = rollup.function == Summary::ShowOriginal || !items.contains(&item);
                if item != Fact::Nothing && is_new {
                    items.push(item);
                }
            }
            return Fact::List(items);
        }
    };
    let Some((_, property)) = schema.find(rollup.property_id) else {
        return Fact::Nothing;
    };
    let values: Vec<_> = found.iter().map(Value::plain).collect();
    let values: Vec<_> = values.iter().map(Option::as_ref).collect();
    match function.of(property, &values, calendar) {
        serde_json::Value::Number(number) => number.as_f64().map_or(Fact::Nothing, Fact::Number),
        serde_json::Value::String(moment) => Moment::try_from(moment).map_or(Fact::Nothing, |from| {
            Fact::Date(DateValue {
                from,
                to: None,
                time_zone: None,
                reminder: None,
            })
        }),
        _ => Fact::Nothing,
    }
}

/// Works out as much as possible with what is known. What is left waits for more.
fn work_out(schema: &Schema, facts: &mut Facts, mut waiting: Vec<Wanted>, calendar: Calendar) -> Vec<Wanted> {
    let mut asked: HashSet<Wanted> = waiting.iter().cloned().collect();
    let mut stored = HashSet::new();
    loop {
        let mut left = Vec::new();
        let mut is_moving = false;
        for (id, page_id) in waiting {
            facts.is_incomplete = false;
            let fact = match schema.works.get(&id).map(|work| &work.how) {
                Some(How::Formula(formula)) => Run::new(facts, clock(calendar), &page_id).carry_out(formula),
                Some(How::Rollup(rollup)) => summarize(schema, *rollup, facts, &page_id, calendar),
                None => facts.value(&page_id, id),
            };
            if facts.is_incomplete {
                left.push((id, page_id));
            } else {
                is_moving = true;
                facts.insert(id, page_id, fact);
            }
        }
        for missing in std::mem::take(&mut facts.missing) {
            if !schema.works.contains_key(&missing.0) {
                stored.insert(missing);
            } else if asked.insert(missing.clone()) {
                left.push(missing);
                is_moving = true;
            }
        }
        waiting = left;
        if !is_moving || waiting.is_empty() {
            facts.missing = stored;
            return waiting;
        }
    }
}

impl Calculator {
    pub(super) async fn new(
        connection: &mut MySqlConnection,
        space_id: &str,
        source: Source,
        calendar: Calendar,
        shows_addresses: bool,
    ) -> Result<Self> {
        Ok(Self {
            schema: Arc::new(Schema::around(connection, space_id, source).await?),
            calendar,
            facts: Facts::default(),
            shows_addresses,
        })
    }

    pub(super) fn seen(&self, source: &Source) -> Source {
        self.schema.seen(source)
    }

    /// Finds out what rows have in some properties.
    async fn find_out(&mut self, connection: &mut MySqlConnection, property_ids: &[Uuid], page_ids: &[String]) -> Result<()> {
        let wanted = property_ids
            .iter()
            .flat_map(|id| page_ids.iter().map(|page_id| (*id, page_id.clone())));
        let mut waiting: Vec<_> = wanted.filter(|(id, page_id)| self.facts.get(*id, page_id).is_none()).collect();
        for _ in 0..MAX_ROUNDS {
            if waiting.is_empty() {
                return Ok(());
            }
            let (schema, calendar) = (self.schema.clone(), self.calendar);
            let mut facts = std::mem::take(&mut self.facts);
            let is_large = waiting.len() > FEW;
            let work = move || {
                let left = work_out(&schema, &mut facts, waiting, calendar);
                (facts, left)
            };
            (self.facts, waiting) = if is_large {
                heavy::run(Domain::Memo, Lane::Shared, work).await?
            } else {
                work()
            };
            // Nothing is left to be read when two of them wait for each other.
            if !self.read_missing(connection).await? || self.facts.count > MAX_FACTS {
                break;
            }
        }
        for (id, page_id) in waiting {
            self.facts.insert(id, page_id, Fact::Nothing);
        }
        Ok(())
    }

    /// Reads what calculations have asked for. Returns whether there was anything.
    async fn read_missing(&mut self, connection: &mut MySqlConnection) -> Result<bool> {
        let titles = std::mem::take(&mut self.facts.missing_titles);
        let people = std::mem::take(&mut self.facts.missing_people);
        let mut properties = HashMap::<Uuid, Vec<String>>::new();
        for (id, page_id) in std::mem::take(&mut self.facts.missing) {
            properties.entry(id).or_default().push(page_id);
        }
        if titles.is_empty() && people.is_empty() && properties.is_empty() {
            return Ok(false);
        }
        if !titles.is_empty() {
            let pages = sqlx::query!(
                "SELECT id, title FROM memo_page WHERE id IN (SELECT id FROM JSON_TABLE(?, '$[*]' COLUMNS (id varchar(36) PATH '$')) AS wanted)",
                Json(&titles)
            );
            for page in pages.fetch_all(&mut *connection).await? {
                self.facts.titles.insert(page.id, page.title);
            }
            for id in titles {
                self.facts.titles.entry(id).or_default();
            }
        }
        if !people.is_empty() {
            let users = sqlx::query!(
                "SELECT id, name, email FROM user WHERE id IN (SELECT id FROM JSON_TABLE(?, '$[*]' COLUMNS (id varchar(36) PATH '$')) AS wanted)",
                Json(&people)
            );
            for user in users.fetch_all(&mut *connection).await? {
                let address = if self.shows_addresses { user.email } else { String::new() };
                self.facts.people.insert(user.id, (user.name, address));
            }
            for id in people {
                self.facts.people.entry(id).or_default();
            }
        }
        let schema = self.schema.clone();
        for (id, page_ids) in properties {
            let ids: Vec<_> = page_ids.iter().map(String::as_str).collect();
            let property = schema.find(id);
            let mut found = match property {
                Some((_, property)) => read_facts(connection, property, &ids).await?,
                None => HashMap::new(),
            };
            let is_checkbox = property.is_some_and(|(_, property)| property.kind == PropertyType::Checkbox);
            for page_id in page_ids {
                let nothing = if is_checkbox { Fact::Flag(false) } else { Fact::Nothing };
                let fact = found.remove(&page_id).unwrap_or(nothing);
                self.facts.insert(id, page_id, fact);
            }
        }
        Ok(true)
    }

    /// Gives rows what their source works out for them.
    pub(super) async fn add_to(
        &mut self,
        connection: &mut MySqlConnection,
        source: &Source,
        rows: &mut HashMap<String, Values>,
        page_ids: &[String],
        is_wanted: impl Fn(Uuid) -> bool,
    ) -> Result<()> {
        let calculated = source.living().filter(|property| property.kind.is_calculated());
        let calculated = calculated.filter_map(|property| Some((property.id.parse::<Uuid>().ok()?, property.kind)));
        let calculated: Vec<_> = calculated.filter(|(id, _)| is_wanted(*id)).collect();
        let ids: Vec<_> = calculated.iter().map(|(id, _)| *id).collect();
        self.find_out(connection, &ids, page_ids).await?;
        for page_id in page_ids {
            for (id, kind) in &calculated {
                let Some(made) = self.facts.get(*id, page_id).and_then(Made::of) else {
                    continue;
                };
                let value = if *kind == PropertyType::Formula {
                    Value::Formula(made)
                } else {
                    Value::Rollup(made)
                };
                rows.entry(page_id.clone()).or_default().insert(*id, value);
            }
        }
        Ok(())
    }

    /// What rows have in properties that are not stored with them, as if somebody had written it.
    pub(super) async fn plain(
        &mut self,
        connection: &mut MySqlConnection,
        property_ids: &[Uuid],
        page_ids: &[String],
    ) -> Result<Vec<(String, Uuid, Value)>> {
        self.find_out(connection, property_ids, page_ids).await?;
        let mut plain = Vec::new();
        for id in property_ids {
            for page_id in page_ids {
                if let Some(value) = self.facts.get(*id, page_id).and_then(Value::plain) {
                    plain.push((page_id.clone(), *id, value));
                }
            }
        }
        Ok(plain)
    }

    /// Everything that rows have in some properties, in the columns that the table of the values has. Queries filter and sort by it as if it
    /// were stored.
    pub(super) async fn table(
        &mut self,
        connection: &mut MySqlConnection,
        seen: &Source,
        property_ids: &[Uuid],
        page_ids: &[String],
    ) -> Result<Vec<Line>> {
        self.find_out(connection, property_ids, page_ids).await?;
        let mut lines = Vec::new();
        // What pages and people are called may be missing at first.
        for _ in 0..2 {
            lines.clear();
            self.facts.is_incomplete = false;
            for id in property_ids {
                let Some(kind) = seen.kind_of(*id) else { continue };
                for page_id in page_ids {
                    let fact = self.facts.get(*id, page_id).cloned().unwrap_or(Fact::Nothing);
                    self.lines(*id, page_id, kind, &fact, &mut lines);
                }
            }
            if !self.facts.is_incomplete {
                break;
            }
            self.read_missing(connection).await?;
        }
        Ok(lines)
    }

    /// What somebody would read in some properties of rows.
    pub(super) async fn texts(
        &mut self,
        connection: &mut MySqlConnection,
        property_ids: &[Uuid],
        page_ids: &[String],
    ) -> Result<HashMap<Wanted, String>> {
        self.find_out(connection, property_ids, page_ids).await?;
        let mut texts = HashMap::new();
        for _ in 0..2 {
            self.facts.is_incomplete = false;
            for id in property_ids {
                for page_id in page_ids {
                    let fact = self.facts.get(*id, page_id).cloned().unwrap_or(Fact::Nothing);
                    let text = Run::new(&mut self.facts, clock(self.calendar), page_id).write(&fact);
                    texts.insert((*id, page_id.clone()), text);
                }
            }
            if !self.facts.is_incomplete {
                break;
            }
            self.read_missing(connection).await?;
        }
        Ok(texts)
    }

    fn lines(&mut self, property_id: Uuid, page_id: &str, kind: PropertyType, fact: &Fact, lines: &mut Vec<Line>) {
        let line = |position| Line {
            page_id: page_id.to_owned(),
            property_id,
            position,
            ..Line::default()
        };
        match (kind, fact) {
            (_, Fact::Nothing) => {}
            (PropertyType::Number, Fact::Number(number)) => lines.push(Line {
                number: Some(*number),
                ..line(0)
            }),
            (PropertyType::Checkbox, Fact::Flag(is_true)) => lines.push(Line {
                number: Some(f64::from(u8::from(*is_true))),
                ..line(0)
            }),
            (PropertyType::Date, Fact::Date(date)) => lines.push(Line {
                date_from: Some(written(date.from.stored())),
                date_to: date.to.map(|to| written(to.stored())),
                has_time: matches!(date.from, Moment::Time(_)),
                ..line(0)
            }),
            (PropertyType::Person | PropertyType::Relation, fact) => {
                let items = if let Fact::List(items) = fact {
                    &**items
                } else {
                    std::slice::from_ref(fact)
                };
                for (position, item) in items.iter().enumerate() {
                    match item {
                        Fact::Person(id) => lines.push(Line {
                            target_user_id: Some(id.clone()),
                            ..line(position)
                        }),
                        Fact::Page(id) => lines.push(Line {
                            target_page_id: Some(id.clone()),
                            ..line(position)
                        }),
                        _ => {}
                    }
                }
            }
            (_, fact) => {
                let text = Run::new(&mut self.facts, clock(self.calendar), page_id).write(fact);
                if !text.is_empty() {
                    lines.push(Line {
                        text: Some(text),
                        ..line(0)
                    });
                }
            }
        }
    }
}

/// Reads what pages have in a property that is not worked out.
async fn read_facts(connection: &mut MySqlConnection, property: &Property, page_ids: &[&str]) -> Result<HashMap<String, Fact>> {
    let of_list = |pages: Vec<(String, Fact)>| {
        let mut lists = HashMap::<String, Vec<Fact>>::new();
        for (page_id, item) in pages {
            lists.entry(page_id).or_default().push(item);
        }
        lists.into_iter().map(|(id, items)| (id, Fact::List(items))).collect()
    };
    let at = |time| {
        Fact::Date(DateValue {
            from: Moment::Time(time),
            to: None,
            time_zone: None,
            reminder: None,
        })
    };
    let ids = Json(page_ids);
    Ok(match property.kind {
        PropertyType::Files => {
            let files = sqlx::query!(
                "SELECT value.page_id, file.name FROM memo_value AS value JOIN memo_file AS file ON file.id = value.file_id
                 WHERE value.property_id = ? AND value.page_id IN (SELECT id FROM JSON_TABLE(?, '$[*]' COLUMNS (id varchar(36) PATH '$')) AS wanted)
                 ORDER BY value.page_id, value.position",
                property.id,
                ids
            );
            let files = files.fetch_all(connection).await?;
            of_list(files.into_iter().map(|file| (file.page_id, Fact::Text(file.name))).collect())
        }
        PropertyType::Relation => of_list(read_targets(connection, property, page_ids).await?),
        PropertyType::Title
        | PropertyType::UniqueId
        | PropertyType::CreatedTime
        | PropertyType::CreatedBy
        | PropertyType::EditedTime
        | PropertyType::EditedBy => {
            let pages = sqlx::query!(
                "SELECT id, title, item_number, created_at, created_by, updated_at, updated_by FROM memo_page
                 WHERE id IN (SELECT id FROM JSON_TABLE(?, '$[*]' COLUMNS (id varchar(36) PATH '$')) AS wanted)",
                ids
            );
            let person = |id: Option<String>| id.map_or(Fact::Nothing, Fact::Person);
            let read = pages.fetch_all(connection).await?.into_iter().map(|page| {
                let fact = match property.kind {
                    PropertyType::Title => Fact::Text(page.title),
                    PropertyType::UniqueId => page.item_number.map_or(Fact::Nothing, |number| {
                        let prefix = property.config.prefix.as_ref();
                        Fact::Text(prefix.map_or_else(|| number.to_string(), |prefix| format!("{prefix}-{number}")))
                    }),
                    PropertyType::CreatedTime => at(page.created_at),
                    PropertyType::EditedTime => at(page.updated_at),
                    PropertyType::CreatedBy => person(page.created_by),
                    _ => person(page.updated_by),
                };
                (page.id, fact)
            });
            read.collect()
        }
        _ => {
            let name = |id: Uuid| {
                let option = property.options.iter().find(|option| option.id == id.to_string());
                option.map_or(Fact::Nothing, |option| Fact::Text(option.name.clone()))
            };
            let values = values_among(connection, property, page_ids).await?;
            let read = values.into_iter().map(|(page_id, value)| {
                let fact = match value {
                    Value::Text(text) | Value::Url(text) | Value::Email(text) | Value::Phone(text) => Fact::Text(text),
                    Value::Place(place) => Fact::Text(place.name),
                    Value::Verification(_) => Fact::Flag(true),
                    Value::Number(number) => Fact::Number(number),
                    Value::Checkbox(is_checked) => Fact::Flag(is_checked),
                    Value::Date(date) => Fact::Date(date),
                    Value::Select(id) | Value::Status(id) => name(id),
                    Value::MultiSelect(ids) => Fact::List(ids.into_iter().map(name).collect()),
                    Value::Person(ids) => Fact::List(ids.into_iter().map(Fact::Person).collect()),
                    Value::Files(_) | Value::Relation(_) | Value::Rollup(_) | Value::Formula(_) => Fact::Nothing,
                };
                (page_id, fact)
            });
            read.collect()
        }
    })
}

/// Reads the rows that a relation leads to, without those in the trash.
async fn read_targets(connection: &mut MySqlConnection, property: &Property, page_ids: &[&str]) -> Result<Vec<(String, Fact)>> {
    if let Some(relation_id) = &property.mirror_of {
        let rows = sqlx::query!(
            r#"SELECT value.target_page_id AS "page_id!", origin.id FROM memo_value AS value
               JOIN memo_property AS original ON original.id = value.property_id
               JOIN memo_page AS origin ON origin.id = value.page_id AND origin.source_id = original.source_id AND origin.trashed_at IS NULL
               WHERE value.property_id = ?
                 AND value.target_page_id IN (SELECT id FROM JSON_TABLE(?, '$[*]' COLUMNS (id varchar(36) PATH '$')) AS wanted)
               ORDER BY origin.position, origin.id"#,
            relation_id,
            Json(page_ids)
        );
        let rows = rows.fetch_all(connection).await?;
        return Ok(rows.into_iter().map(|row| (row.page_id, Fact::Page(row.id))).collect());
    }
    let rows = sqlx::query!(
        "SELECT value.page_id, target.id FROM memo_value AS value
         JOIN memo_page AS target ON target.id = value.target_page_id AND target.trashed_at IS NULL
         WHERE value.property_id = ? AND value.page_id IN (SELECT id FROM JSON_TABLE(?, '$[*]' COLUMNS (id varchar(36) PATH '$')) AS wanted)
         ORDER BY value.page_id, value.position",
        property.id,
        Json(page_ids)
    );
    let rows = rows.fetch_all(connection).await?;
    Ok(rows.into_iter().map(|row| (row.page_id, Fact::Page(row.id))).collect())
}

/// A formula that somebody is still writing.
#[derive(Clone, Debug, Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct FormulaDraft {
    source_id: Uuid,
    #[garde(length(chars, max = MAX_FORMULA_CHARS))]
    expression: String,
    /// A row to try it with.
    page_id: Option<Uuid>,
}

/// Whether a formula can be read, and what it comes to.
#[derive(Debug, Default, Serialize)]
pub struct FormulaCheck {
    error: Option<FormulaMistake>,
    /// What it comes to for every row.
    result: Option<serde_json::Value>,
    /// The formula with the ids of the properties.
    expression: Option<String>,
    value: Option<Made>,
}

#[derive(Debug, Serialize)]
pub struct FormulaMistake {
    message: String,
    /// Where it is, in the units in which browsers count letters.
    position: usize,
}

impl FormulaCheck {
    fn refused(mistake: &Mistake, text: &str) -> Self {
        Self {
            error: Some(FormulaMistake {
                message: mistake.message.to_string(),
                position: mistake.place(text),
            }),
            ..Self::default()
        }
    }
}

impl Memo {
    pub(in crate::memo) async fn calendar(&self, user_id: &str, zone: Option<crate::memo::settings::TimeZone>) -> Result<Calendar> {
        let settings = self.settings(user_id).await?;
        Ok(Calendar::new(zone.unwrap_or(settings.time_zone), settings.week_starts_on))
    }

    /// Adds what is worked out to rows of one source.
    pub(super) async fn calculate(&self, user_id: &str, space_id: &str, rows: &mut [Row]) -> Result<()> {
        let Some(source_id) = rows.first().and_then(|row| row.page.source_id.clone()) else {
            return Ok(());
        };
        let mut connection = self.database.acquire().await?;
        let source = Source::find(&mut connection, space_id, &source_id).await?;
        if !source.living().any(|property| property.kind.is_calculated()) {
            return Ok(());
        }
        let calendar = self.calendar(user_id, None).await?;
        let mut calculator = Calculator::new(&mut connection, space_id, source.clone(), calendar, true).await?;
        let ids: Vec<_> = rows.iter().map(|row| row.page.id.clone()).collect();
        let mut made = HashMap::new();
        calculator.add_to(&mut connection, &source, &mut made, &ids, |_| true).await?;
        for row in rows {
            row.values.extend(made.remove(&row.page.id).unwrap_or_default());
        }
        Ok(())
    }

    /// Reads a formula without storing it.
    pub async fn check_formula(&self, user_id: &str, draft: FormulaDraft) -> Result<FormulaCheck> {
        let space = self.home(user_id, draft.source_id, Role::Editor).await?;
        if space.user_id != user_id {
            self.see_related(user_id, &space, draft.source_id).await?;
            if let Some(page_id) = draft.page_id {
                self.open(user_id, &page_id.to_string(), Role::Viewer).await?;
            }
        }
        let calendar = self.calendar(user_id, None).await?;
        let mut connection = self.database.acquire().await?;
        let source = Source::find(&mut connection, &space.id, &draft.source_id.to_string()).await?;
        // It may read what a relation leads to, even if no other formula does.
        let targets = source
            .living()
            .filter_map(|property| property.config.relation.map(|relation| relation.source_id));
        let targets: Vec<_> = targets.collect();
        let mut schema = Schema::around(&mut connection, &space.id, source.clone()).await?;
        for target in sources_among(&mut connection, &space.id, &targets).await? {
            if !schema.sources.contains_key(&target.id) {
                let around = Schema::around(&mut connection, &space.id, target).await?;
                schema.sources.extend(around.sources);
            }
        }
        let mut schema = Schema::read(schema.sources);
        let formula = match Formula::read(&draft.expression, &source.id, &schema) {
            Ok(formula) => formula,
            Err(mistake) => return Ok(FormulaCheck::refused(&mistake, &draft.expression)),
        };
        let mut check = FormulaCheck {
            result: Some(formula.kind.to_json()),
            expression: Some(formula.text.clone()),
            ..FormulaCheck::default()
        };
        if let Some(page_id) = draft.page_id {
            let page = Page::find(&mut connection, &space.id, &page_id.to_string()).await?;
            if page.source_id.as_ref() != Some(&source.id) {
                return Err(AppError::MemoNoRow);
            }
            let id = Uuid::new_v4();
            let work = Work {
                kind: formula.kind.clone(),
                how: How::Formula(formula),
                level: 1,
            };
            schema.works.insert(id, work);
            let mut calculator = Calculator {
                schema: Arc::new(schema),
                calendar,
                facts: Facts::default(),
                shows_addresses: true,
            };
            calculator.find_out(&mut connection, &[id], std::slice::from_ref(&page.id)).await?;
            check.value = calculator.facts.get(id, &page.id).and_then(Made::of);
        }
        Ok(check)
    }

    /// What a formula comes to for one row.
    pub(in crate::memo) async fn evaluate(&self, user_id: &str, source_id: Uuid, expression: &str, page_id: Uuid) -> Result<Option<Made>> {
        let draft = FormulaDraft {
            source_id,
            expression: expression.to_owned(),
            page_id: Some(page_id),
        };
        let check = self.check_formula(user_id, draft).await?;
        if check.error.is_some() {
            return Err(AppError::MemoFormulaInvalid);
        }
        Ok(check.value)
    }
}
