//! The functions of formulas, with the names that they have in Notion.

use super::Kind;

#[derive(Clone, Copy, Debug, PartialEq, Eq, strum::EnumString)]
#[strum(serialize_all = "camelCase")]
pub enum Function {
    // Signs stand for the ones up to here, and they have no names.
    Negate,
    Above,
    AtLeast,
    Below,
    AtMost,

    If,
    Ifs,
    And,
    Or,
    Not,
    Empty,
    Equal,
    Unequal,

    Length,
    Substring,
    Contains,
    Test,
    Match,
    Replace,
    ReplaceAll,
    Lower,
    Upper,
    Trim,
    Repeat,
    PadStart,
    PadEnd,
    Link,
    Style,
    Unstyle,
    Format,
    FormatNumber,

    Add,
    Subtract,
    Multiply,
    Divide,
    Mod,
    Pow,
    Min,
    Max,
    Sum,
    Median,
    Mean,
    Abs,
    Round,
    Ceil,
    Floor,
    Sqrt,
    Cbrt,
    Exp,
    Ln,
    Log10,
    Log2,
    Sign,
    Pi,
    E,
    ToNumber,

    Now,
    Today,
    Minute,
    Hour,
    Day,
    Date,
    Week,
    Month,
    Year,
    DateAdd,
    DateSubtract,
    DateBetween,
    DateRange,
    DateStart,
    DateEnd,
    Timestamp,
    FromTimestamp,
    FormatDate,
    ParseDate,

    Name,
    Email,
    Id,

    At,
    First,
    Last,
    Slice,
    Concat,
    Sort,
    Reverse,
    Join,
    Split,
    Unique,
    Includes,
    Find,
    FindIndex,
    Filter,
    Some,
    Every,
    Map,
    Flat,
    Count,
}

/// What a function can work with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Want {
    Anything,
    Number,
    Date,
    Person,
    Page,
    List,
}

impl Function {
    pub fn has_name(self) -> bool {
        !matches!(self, Self::Negate | Self::Above | Self::AtLeast | Self::Below | Self::AtMost)
    }

    /// How many parts it takes at least and at most.
    pub fn arity(self) -> (usize, usize) {
        const MANY: usize = 100;
        match self {
            Self::Now | Self::Today | Self::Pi | Self::E => (0, 0),
            Self::Id => (0, 1),
            Self::Min | Self::Max | Self::Sum | Self::Median | Self::Mean | Self::Style | Self::Unstyle | Self::Concat => (1, MANY),
            Self::And | Self::Or => (2, MANY),
            Self::Ifs => (3, MANY),
            Self::Round | Self::Sort | Self::Join | Self::Split => (1, 2),
            Self::If | Self::Substring | Self::Slice | Self::FormatNumber => (2, 3),
            Self::PadStart | Self::PadEnd | Self::Replace | Self::ReplaceAll | Self::DateAdd | Self::DateSubtract | Self::DateBetween => {
                (3, 3)
            }
            Self::Equal
            | Self::Unequal
            | Self::Above
            | Self::AtLeast
            | Self::Below
            | Self::AtMost
            | Self::Contains
            | Self::Test
            | Self::Match
            | Self::Repeat
            | Self::Link
            | Self::Add
            | Self::Subtract
            | Self::Multiply
            | Self::Divide
            | Self::Mod
            | Self::Pow
            | Self::DateRange
            | Self::FormatDate
            | Self::At
            | Self::Includes
            | Self::Find
            | Self::FindIndex
            | Self::Filter
            | Self::Some
            | Self::Every
            | Self::Map => (2, 2),
            _ => (1, 1),
        }
    }

    /// Whether the second part is looked at again for each item of the list, as `current`.
    pub fn is_for_each(self) -> bool {
        matches!(
            self,
            Self::Sort | Self::Find | Self::FindIndex | Self::Filter | Self::Some | Self::Every | Self::Map
        )
    }

    /// What the part at a place has to be.
    pub fn want(self, place: usize) -> Want {
        match (self, place) {
            (
                Self::Subtract
                | Self::Multiply
                | Self::Divide
                | Self::Mod
                | Self::Pow
                | Self::Negate
                | Self::Abs
                | Self::Round
                | Self::Ceil
                | Self::Floor
                | Self::Sqrt
                | Self::Cbrt
                | Self::Exp
                | Self::Ln
                | Self::Log10
                | Self::Log2
                | Self::Sign
                | Self::FromTimestamp,
                _,
            )
            | (Self::FormatNumber, 0 | 2)
            | (Self::Substring | Self::Slice, 1..)
            | (Self::Repeat | Self::PadStart | Self::PadEnd | Self::DateAdd | Self::DateSubtract | Self::At, 1) => Want::Number,
            (
                Self::Minute
                | Self::Hour
                | Self::Day
                | Self::Date
                | Self::Week
                | Self::Month
                | Self::Year
                | Self::DateStart
                | Self::DateEnd
                | Self::Timestamp
                | Self::DateAdd
                | Self::DateSubtract
                | Self::FormatDate,
                0,
            )
            | (Self::DateBetween | Self::DateRange, 0 | 1) => Want::Date,
            (Self::Name | Self::Email, _) => Want::Person,
            (Self::Id, _) => Want::Page,
            (
                Self::At
                | Self::First
                | Self::Last
                | Self::Slice
                | Self::Sort
                | Self::Reverse
                | Self::Join
                | Self::Unique
                | Self::Includes
                | Self::Find
                | Self::FindIndex
                | Self::Filter
                | Self::Some
                | Self::Every
                | Self::Map
                | Self::Flat
                | Self::Count,
                0,
            )
            | (Self::Concat, _) => Want::List,
            _ => Want::Anything,
        }
    }

    /// What it makes of its parts.
    pub fn kind(self, parts: &[Kind]) -> Kind {
        let first = || parts.first().cloned().unwrap_or(Kind::Anything);
        let list = |kind| Kind::List(Box::new(kind));
        match self {
            Self::If => parts[1..].iter().cloned().fold(Kind::Nothing, Kind::or),
            Self::Ifs => {
                let results = parts.chunks(2).map(|pair| pair.last().cloned().unwrap_or(Kind::Nothing));
                results.fold(Kind::Nothing, Kind::or)
            }
            Self::Add if parts.iter().all(Kind::is_number) => Kind::Number,
            Self::Add if parts.contains(&Kind::Anything) => Kind::Anything,
            Self::And
            | Self::Or
            | Self::Not
            | Self::Empty
            | Self::Equal
            | Self::Unequal
            | Self::Above
            | Self::AtLeast
            | Self::Below
            | Self::AtMost
            | Self::Contains
            | Self::Test
            | Self::Includes
            | Self::Some
            | Self::Every => Kind::Checkbox,
            Self::Add
            | Self::Substring
            | Self::Replace
            | Self::ReplaceAll
            | Self::Lower
            | Self::Upper
            | Self::Trim
            | Self::Repeat
            | Self::PadStart
            | Self::PadEnd
            | Self::Link
            | Self::Style
            | Self::Unstyle
            | Self::Format
            | Self::FormatNumber
            | Self::FormatDate
            | Self::Name
            | Self::Email
            | Self::Id
            | Self::Join => Kind::Text,
            Self::Now
            | Self::Today
            | Self::DateAdd
            | Self::DateSubtract
            | Self::DateRange
            | Self::DateStart
            | Self::DateEnd
            | Self::FromTimestamp
            | Self::ParseDate => Kind::Date,
            Self::Match | Self::Split => list(Kind::Text),
            Self::At | Self::First | Self::Last | Self::Find => first().item(),
            Self::Slice | Self::Sort | Self::Reverse | Self::Unique | Self::Filter => first(),
            Self::Concat => list(parts.iter().cloned().map(Kind::item).fold(Kind::Nothing, Kind::or)),
            Self::Map => list(parts.get(1).cloned().unwrap_or(Kind::Anything)),
            Self::Flat => match first().item() {
                Kind::List(item) => Kind::List(item),
                item => list(item),
            },
            _ => Kind::Number,
        }
    }
}
