use chrono::DateTime;

use super::*;
use crate::memo::source::{DateValue, Moment};

const PRICE: Uuid = Uuid::from_u128(1);
const DAY: Uuid = Uuid::from_u128(2);
const BOOKS: Uuid = Uuid::from_u128(3);
const TITLE: Uuid = Uuid::from_u128(4);
const PEOPLE: Uuid = Uuid::from_u128(5);

struct Shelf;

impl Schema for Shelf {
    fn property(&self, source_id: &str, name: &str) -> Result<(Uuid, Kind), Gap> {
        let list = |kind| Kind::List(Box::new(kind));
        let known = [
            ("책장", "책", BOOKS, list(Kind::Page("책".to_owned()))),
            ("책장", "날", DAY, Kind::Date),
            ("책", "이름", TITLE, Kind::Text),
            ("책", "값", PRICE, Kind::Number),
            ("책", "사람", PEOPLE, list(Kind::Person)),
        ];
        let found = known
            .into_iter()
            .find(|(source, known, id, _)| *source == source_id && (*known == name || id.to_string() == name));
        found.map(|(_, _, id, kind)| (id, kind)).ok_or(Gap::Missing)
    }
}

impl Rows for Shelf {
    fn value(&mut self, page_id: &str, property_id: Uuid) -> Fact {
        match (page_id, property_id) {
            ("row", BOOKS) => Fact::List(["one", "two", "three"].map(|id| Fact::Page(id.to_owned())).into()),
            ("row", DAY) => Fact::Date(DateValue {
                from: Moment::try_from("2027-01-31".to_owned()).unwrap(),
                to: None,
                time_zone: None,
                reminder: None,
            }),
            ("one", PRICE) => Fact::Number(12000.0),
            ("two", PRICE) => Fact::Number(9000.0),
            (id, TITLE) => Fact::Text(self.title(id)),
            ("one", PEOPLE) => Fact::List(vec![Fact::Person("user".to_owned())]),
            _ => Fact::Nothing,
        }
    }

    fn title(&mut self, page_id: &str) -> String {
        match page_id {
            "one" => "소설".to_owned(),
            "two" => "시".to_owned(),
            _ => "사전".to_owned(),
        }
    }

    fn person(&mut self, id: &str, wants_address: bool) -> String {
        if wants_address {
            format!("{id}@example.com")
        } else {
            "가람".to_owned()
        }
    }
}

fn clock() -> Clock {
    Clock {
        zone: chrono_tz::Asia::Seoul,
        now: DateTime::parse_from_rfc3339("2027-02-03T18:30:40Z").unwrap().to_utc(),
    }
}

fn run(text: &str) -> Fact {
    let formula = Formula::read(text, "책장", &Shelf).unwrap_or_else(|mistake| panic!("{text}: {mistake:?}"));
    Run::new(&mut Shelf, clock(), "row").carry_out(&formula)
}

fn written(text: &str) -> String {
    let Fact::Text(text) = run(&format!("format({text})")) else {
        panic!("{text}")
    };
    text
}

fn mistake(text: &str) -> (usize, String) {
    let mistake = Formula::read(text, "책장", &Shelf).expect_err(text);
    (mistake.place(text), mistake.message.into_owned())
}

#[test]
fn calculates_in_the_usual_order() {
    for (text, expected) in [
        ("1 + 2 * 3", "7"),
        ("(1 + 2) * 3", "9"),
        ("-2 ^ 2", "-4"),
        ("2 ^ 3 ^ 2", "512"),
        ("7 % 4 - 10 / 4", "0.5"),
        ("1 + 1 == 2 && !false", "true"),
        ("not true or 3 > 2", "true"),
        ("true ? false ? 1 : 2 : 3", "2"),
        ("\"a\" + 1 + 2", "a12"),
        ("1 / 0", ""),
        ("round(1.005, 2)", "1.01"),
        ("round(-2.5)", "-2"),
        ("round(1234, -2)", "1200"),
        ("mean([1, 2], 6)", "3"),
        ("median(1, 9, 3, 4)", "3.5"),
        ("toNumber(\"1,200\") + 1", "1201"),
        ("/* 설명 */ 1.max(2)", "2"),
    ] {
        assert_eq!(written(text), expected, "{text}");
    }
}

#[test]
fn works_with_texts_and_lists() {
    for (text, expected) in [
        (r#""안녕하세요".substring(2, 4)"#, "하세"),
        (r#""a1b22".replaceAll("[0-9]+", "<$0>")"#, "a<1>b<22>"),
        (r#""a1b22".replace("([a-z])(\d)", "$2$1x")"#, "1axb22"),
        (r#""a1b22".match("\d+").join("/")"#, "1/22"),
        (r#""7".padStart(3, "0")"#, "007"),
        (r#""a,b,a".split(",").unique().length()"#, "2"),
        ("[3, 1, 2].sort().reverse().at(0)", "3"),
        ("[1, 2, 3, 4].slice(1, -1).sum()", "5"),
        ("[1, 2, 3].map(current * index).sum()", "8"),
        ("[1, 2, 3].findIndex(current > 5)", "-1"),
        ("[[1, 2], [3]].flat().every(current > 0)", "true"),
        ("[1, 2].includes(2)", "true"),
        ("[1, 2].last()", "2"),
        ("[].first().empty()", "true"),
        ("let(a, 2, lets(b, a + 1, c, b * 2, a + b + c))", "11"),
        ("ifs(1 > 2, \"가\", 2 > 1, \"나\", \"다\")", "나"),
        ("formatNumber(1234567.891, \"commas\", 1)", "1,234,567.9"),
        ("formatNumber(0.256, \"percent\")", "25.6%"),
        ("formatNumber(-1200, \"won\")", "₩-1,200"),
    ] {
        assert_eq!(written(text), expected, "{text}");
    }
}

#[test]
fn knows_the_calendar_of_the_user() {
    for (text, expected) in [
        ("today()", "2027-02-04"),
        ("now()", "2027-02-04 03:30"),
        ("hour(now()) * 100 + minute(now())", "330"),
        ("day(today())", "4"),
        ("week(today())", "5"),
        (r#"prop("날").dateAdd(1, "months")"#, "2027-02-28"),
        (r#"prop("날").dateAdd(1, "hours")"#, "2027-01-31 01:00"),
        (r#"dateBetween(today(), prop("날"), "days")"#, "4"),
        (r#"dateBetween(prop("날"), parseDate("2026-02-01"), "months")"#, "11"),
        (r#"dateBetween(prop("날"), today(), "weeks")"#, "0"),
        (r#"dateRange(prop("날"), today()).dateEnd()"#, "2027-02-04"),
        (
            r#"formatDate(now(), "YYYY년 MMMM D일 dddd A h:mm [Q]Q")"#,
            "2027년 2월 4일 목요일 오전 3:30 Q1",
        ),
        (r#"parseDate("2027-02-03T10:00") < now()"#, "true"),
        ("fromTimestamp(timestamp(now())) == now()", "true"),
    ] {
        assert_eq!(written(text), expected, "{text}");
    }
}

#[test]
fn reads_other_rows() {
    assert_eq!(written(r#"prop("책").map(current.prop("값")).sum()"#), "21000");
    let names = r#"prop("책").filter(current.prop("값") >= 9000).sort(current.prop("값")).map(current.prop("이름"))"#;
    assert_eq!(written(names), "시, 소설");
    assert_eq!(written(r#"prop("책")"#), "소설, 시, 사전");
    assert_eq!(
        written(r#"prop("책").first().prop("사람").map(email(current))"#),
        "user@example.com"
    );
    let formula = Formula::read(r#"prop("책").map(current.prop("값"))"#, "책장", &Shelf).unwrap();
    assert_eq!(formula.properties, [PRICE, BOOKS]);
    assert_eq!(formula.kind, Kind::List(Box::new(Kind::Number)));
    assert_eq!(formula.text, format!("prop(\"{BOOKS}\").map(current.prop(\"{PRICE}\"))"));
    let again = Formula::read(&formula.text, "책장", &Shelf).unwrap();
    assert_eq!(again.text, formula.text);
}

#[test]
fn tells_what_is_wrong_and_where() {
    assert_eq!(mistake("1 +").0, 3);
    assert_eq!(mistake("\"가\" + 없음").0, 6);
    assert_eq!(mistake("abs(\"가\")"), (4, "여기에는 숫자가 와야 합니다".to_owned()));
    assert_eq!(mistake("prop(\"없음\")"), (5, "없음 이라는 속성이 없습니다".to_owned()));
    assert_eq!(mistake("prop(\"책\").prop(\"값\")").1, "목록의 속성은 map 으로 읽습니다");
    assert_eq!(mistake("noSuch(1)").1, "noSuch 은 없는 함수입니다");
    assert_eq!(mistake("negate(1)").1, "negate 은 없는 함수입니다");
    assert_eq!(mistake("round(1, 2, 3)").0, 0);
    assert_eq!(mistake("\"안").1, "따옴표가 닫히지 않습니다");
    for deep in [
        "(".repeat(5000),
        "-".repeat(5000),
        format!("1{}", "+1".repeat(5000)),
        "!1^".repeat(5000),
    ] {
        assert_eq!(mistake(&deep).1, "수식이 너무 깊습니다");
    }
}

#[test]
fn stops_when_it_becomes_too_much() {
    let long = "lets(a, \"가나다라\".repeat(1000), b, a + a + a, b + b + b + b)";
    assert_eq!(run(long), Fact::Nothing);
    let list = "[1,2,3,4,5,6,7,8,9,10]";
    let many = format!("{list}.map({list}.map({list}.map({list}.map({list}.map(1)))))");
    assert_eq!(run(&many), Fact::Nothing);
    assert_eq!(run("\"a\".test(\"(\")"), Fact::Nothing);
}
