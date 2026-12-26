use sqlx::query;

use super::*;
use crate::{
    golden,
    rbms::{
        table::testing::{
            Published, Publisher, SATELLITE_DATA, SATELLITE_HEADER, STELLA_DATA, STELLA_HEADER, entries, entry, stella_header,
        },
        testing::{GameServer, Request},
    },
};

const NORMAL: RefreshOptions = RefreshOptions {
    allows_large_changes: false,
    is_preview: false,
};
const PREVIEW: RefreshOptions = RefreshOptions {
    is_preview: true,
    ..NORMAL
};
const FORCED: RefreshOptions = RefreshOptions {
    allows_large_changes: true,
    ..NORMAL
};

#[derive(Debug, PartialEq, Eq, sqlx::FromRow)]
struct Row {
    data_url: String,
    data_sha256: String,
    entry_count: i32,
    level_count: i32,
    fetched_at: i64,
    checked_at: i64,
    last_outcome: String,
}

async fn start(name: &str) -> (GameServer, Publisher, Rbms) {
    let server = GameServer::start(name).await;
    let publisher = Publisher::start().await;
    let rbms = publisher.application(&server);
    (server, publisher, rbms)
}

async fn row(server: &GameServer, id: &str) -> Option<Row> {
    let row = sqlx::query_as("SELECT * FROM rbms_table_snapshot WHERE table_id = ?").bind(id);
    row.fetch_optional(server.database()).await.unwrap()
}

/// Makes the copies old enough that new times differ from theirs.
async fn age(server: &GameServer) {
    let update = query!("UPDATE rbms_table_snapshot SET fetched_at = 1760000000000, checked_at = 1760000000000");
    update.execute(server.database()).await.unwrap();
}

/// What happened to both tables, with the numbers of all, new, lost and moved charts.
async fn refresh(rbms: &Rbms, options: RefreshOptions) -> [(Outcome, Option<Reason>, Option<[usize; 4]>); 2] {
    let reports = rbms.refresh_tables(options).await.unwrap();
    assert_eq!(
        reports.iter().map(|report| report.table_id).collect::<Vec<_>>(),
        ["stella-st", "stella-sl"]
    );
    let reports = reports.into_iter().map(|report| {
        let numbers = report.entries.map(|entries| {
            let [added, removed, releveled] = [report.added, report.removed, report.releveled].map(Option::unwrap);
            [entries, added, removed, releveled]
        });
        (report.outcome, report.reason, numbers)
    });
    reports.collect::<Vec<_>>().try_into().unwrap()
}

async fn refresh_stella(rbms: &Rbms, options: RefreshOptions) -> (Outcome, Option<Reason>, Option<[usize; 4]>) {
    let [stella, _] = refresh(rbms, options).await;
    stella
}

#[test]
fn judges_changes_like_the_original() {
    for (input, output) in golden::cases(include_str!("../../../../tools/compare/golden/rbms/table-change.json")) {
        let number = |name: &str| input[name].as_u64().map(|number| usize::try_from(number).unwrap());
        let difference = Difference {
            releveled: number("changed").unwrap(),
            ..Difference::default()
        };
        let allows_large_changes = input["allowLargeChange"].as_bool().unwrap();
        let judged = judge(
            number("previousCount"),
            number("nextCount").unwrap(),
            difference,
            allows_large_changes,
        );
        assert_eq!(judged.err().map(<&str>::from), output.as_str(), "{input}");
    }
}

#[test]
fn counts_what_differs() {
    let table = |charts: &[(usize, &str)]| -> Vec<TableEntry> {
        let content: Value = charts.iter().map(|(number, level)| entry(*number, level)).collect();
        read_entries(content.to_string().as_bytes()).unwrap()
    };
    let known = table(&[(1, "1"), (2, "2"), (3, "3")]);
    let new = table(&[(4, "1"), (2, "3"), (3, "3"), (5, "1")]);
    let expected = Difference {
        added: 2,
        removed: 1,
        releveled: 1,
    };
    assert_eq!(compare(&known, &new), expected);
    assert_eq!(compare(&[], &new).added, 4);
    assert_eq!(compare(&new, &new), Difference::default());
}

#[test]
fn names_everything_like_the_original() {
    let source = &REMOTE_TABLES[0];
    let mut report = TableRefreshReport::new(source, Outcome::Rejected, Some(Reason::DuplicateMd5));
    assert_eq!(report.mark(), "rejected:duplicate_md5");
    assert_eq!(
        serde_json::to_string(&report).unwrap(),
        r#"{"tableId":"stella-st","outcome":"rejected","reason":"duplicate_md5","entries":null,"added":null,"removed":null,"releveled":null,"courses":null,"awarded":null}"#
    );
    report.courses = Some(CoursePlan::default());
    assert_eq!(
        serde_json::to_value(&report).unwrap()["courses"],
        serde_json::json!({ "id": "", "inserted": 0, "changed": 0, "unchanged": 0, "deactivated": 0, "danCourses": 0, "newDanHashes": [] })
    );
}

#[tokio::test]
async fn asks_for_a_turn_until_there_is_one() {
    let after = async |refusals: usize| {
        let mut asked = 0;
        let result = insist(|| {
            asked += 1;
            std::future::ready(if asked > refusals { Ok(()) } else { Err(Busy) })
        });
        let result = result.await;
        (result, asked)
    };
    assert_eq!(after(0).await, (Ok(()), 1));
    assert_eq!(after(TURN_ATTEMPTS - 1).await, (Ok(()), TURN_ATTEMPTS));
    assert_eq!(after(TURN_ATTEMPTS).await, (Err(Busy), TURN_ATTEMPTS));
    // The table remembers a refusal, but not something broken.
    assert!(matches!(Failure::from(Busy), Failure::Refused(Reason::UnexpectedError)));
}

/// Keeps every turn of the application for longer than one attempt waits.
fn occupy_turns(duration: Duration) {
    let processors = std::thread::available_parallelism().map_or(1, std::num::NonZero::get);
    for _ in 0..processors.max(2) - 1 {
        tokio::spawn(heavy::run(Domain::Rbms, Lane::Shared, move || std::thread::sleep(duration)));
    }
}

#[tokio::test]
#[ignore = "takes the turns of all other tests, so it has to run alone"]
async fn copies_a_table_although_others_are_busy() {
    let (server, publisher, rbms) = start("rbms_refresh_busy").await;
    refresh(&rbms, NORMAL).await;
    age(&server).await;
    publisher.publish(STELLA_DATA, &entries(610));
    occupy_turns(Duration::from_secs(5));
    tokio::task::yield_now().await;
    assert_eq!(refresh_stella(&rbms, NORMAL).await, (Outcome::Saved, None, Some([610, 10, 0, 0])));

    age(&server).await;
    publisher.publish(STELLA_DATA, &entries(620));
    occupy_turns(Duration::from_secs(40));
    tokio::task::yield_now().await;
    let expected = (Outcome::Failed, Some(Reason::UnexpectedError), None);
    assert_eq!(refresh_stella(&rbms, NORMAL).await, expected);
    let kept = row(&server, "stella-st").await.unwrap();
    assert_eq!((kept.entry_count, kept.last_outcome.as_str()), (610, "failed:unexpected_error"));
    assert!(kept.checked_at > 1_760_000_000_000);
    server.stop().await;
}

#[tokio::test]
async fn copies_tables_once_and_then_only_looks_at_them() {
    let (server, publisher, rbms) = start("rbms_refresh_copy").await;
    let before = Timestamp::now().millis();
    let [stella, satellite] = refresh(&rbms, NORMAL).await;
    assert_eq!(stella, (Outcome::Saved, None, Some([600, 600, 0, 0])));
    assert_eq!(satellite, (Outcome::Saved, None, Some([700, 700, 0, 0])));
    let requests = publisher.requests();
    let paths: Vec<_> = requests.iter().map(|(path, _)| path.as_str()).collect();
    assert_eq!(paths, [STELLA_HEADER, STELLA_DATA, SATELLITE_HEADER, SATELLITE_DATA]);
    for (_, headers) in requests {
        assert_eq!(headers["user-agent"], AGENT);
        assert_eq!(headers["accept"], "application/json");
    }
    let first = row(&server, "stella-st").await.unwrap();
    assert_eq!(
        (first.data_url.as_str(), first.entry_count, first.level_count),
        ("https://stellabms.xyz/st/score.json", 600, 13)
    );
    assert_eq!(first.data_sha256, sha256(entries(600).to_string().as_bytes()));
    assert_eq!((first.last_outcome.as_str(), first.checked_at), ("saved", first.fetched_at));
    assert!(first.fetched_at >= before);
    let stored = copy::load(server.database(), "stella-st").await.unwrap().unwrap();
    assert_eq!(copy::decompress(&stored.header_gz).unwrap(), stella_header().to_string().as_bytes());
    assert_eq!(copy::decompress(&stored.data_gz).unwrap(), entries(600).to_string().as_bytes());

    age(&server).await;
    assert_eq!(
        refresh_stella(&rbms, NORMAL).await,
        (Outcome::Unchanged, None, Some([600, 0, 0, 0]))
    );
    let second = row(&server, "stella-st").await.unwrap();
    assert_eq!((second.fetched_at, second.last_outcome.as_str()), (1_760_000_000_000, "unchanged"));
    assert!(second.checked_at >= before);

    // A header that differs in nothing that counts is stored as well.
    let mut header = stella_header();
    header["last_update"] = "2026-10-23".into();
    publisher.publish(STELLA_HEADER, &header);
    assert_eq!(refresh_stella(&rbms, NORMAL).await, (Outcome::Saved, None, Some([600, 0, 0, 0])));
    publisher.publish(STELLA_DATA, &entries(605));
    assert_eq!(refresh_stella(&rbms, NORMAL).await, (Outcome::Saved, None, Some([605, 5, 0, 0])));
    let summary = server.send(&Request::get("/fe/tables/stella-st")).await;
    assert_eq!(summary.body["data"]["table"]["entry_count"], 605);
    server.stop().await;
}

/// A table with something wrong, what has to come of it, and how many files of it are asked for.
type Wrong = (Published, Published, Reason, Option<[usize; 4]>, usize);

fn text(content: &'static str) -> Published {
    Published::Content(200, content.into())
}

fn content(content: &Value) -> Published {
    Published::Content(200, content.to_string().into())
}

/// Headers that are not those of the table. Its entries are only asked for when the header is right.
fn wrong_headers() -> Vec<Wrong> {
    let changed = |name: &str, value: &str| {
        let mut header = stella_header();
        header[name] = value.into();
        content(&header)
    };
    let large = || Bytes::from(vec![b' '; MAX_HEADER_BYTES + 1]);
    let headers = [
        (Published::Redirect, Reason::FetchFailed),
        (Published::Broken, Reason::FetchFailed),
        (Published::Content(503, "{}".into()), Reason::HttpStatus),
        (Published::Content(204, Bytes::new()), Reason::HttpStatus),
        (Published::Endless(MAX_HEADER_BYTES + 1), Reason::TooLarge),
        (Published::Content(200, large()), Reason::TooLarge),
        (Published::Content(404, large()), Reason::TooLarge),
        (text("<html></html>"), Reason::NotJson),
        (text("[]"), Reason::HeaderInvalid),
        (changed("name", "Other"), Reason::NameMismatch),
        (changed("symbol", "sl"), Reason::SymbolMismatch),
        (changed("data_url", "https://evil.example.test/score.json"), Reason::DataUrlOffSite),
        (changed("data_url", "https://a:b@stellabms.xyz/st/score.json"), Reason::FetchFailed),
    ];
    let cases = headers.into_iter();
    cases
        .map(|(header, reason)| (header, content(&entries(1000)), reason, None, 1))
        .collect()
}

/// Entries that may not replace a table with a thousand charts.
fn wrong_entries() -> Vec<Wrong> {
    let moved: Value = (1..=1000)
        .map(|number| entry(number, if number <= 251 { "moved" } else { "1" }))
        .collect();
    let releveled = (1..=1000).filter(|number| *number <= 251 || number % 13 != 1).count();
    let mut duplicate = entries(1000);
    duplicate.as_array_mut().unwrap().push(entry(1, "1"));
    let cases = [
        (Published::Endless(MAX_DATA_BYTES + 1), Reason::TooLarge, None),
        (Published::Broken, Reason::FetchFailed, None),
        (text("[{ \"md5\": \"bad\" }]"), Reason::EntriesInvalid, None),
        (content(&duplicate), Reason::DuplicateMd5, None),
        (text("[]"), Reason::TooFewEntries, Some([0, 0, 1000, 0])),
        (content(&entries(899)), Reason::Shrank, Some([899, 0, 101, 0])),
        (content(&moved), Reason::ChangedTooMuch, Some([1000, 0, 0, releveled])),
    ];
    let cases = cases.into_iter();
    cases
        .map(|(entries, reason, numbers)| (content(&stella_header()), entries, reason, numbers, 2))
        .collect()
}

#[tokio::test]
async fn keeps_the_copy_when_something_is_wrong_with_the_table() {
    let (server, publisher, rbms) = start("rbms_refresh_refuse").await;
    publisher.publish(STELLA_DATA, &entries(1000));
    refresh(&rbms, NORMAL).await;
    let known = row(&server, "stella-st").await.unwrap();
    for (header, data, reason, numbers, asked) in wrong_headers().into_iter().chain(wrong_entries()) {
        publisher.answer_with(STELLA_HEADER, header);
        publisher.answer_with(STELLA_DATA, data);
        age(&server).await;
        publisher.requests();
        let [stella, satellite] = refresh(&rbms, NORMAL).await;
        let is_failure = matches!(reason, Reason::FetchFailed | Reason::HttpStatus | Reason::TooLarge);
        let (outcome, name) = if is_failure {
            (Outcome::Failed, "failed")
        } else {
            (Outcome::Rejected, "rejected")
        };
        assert_eq!(stella, (outcome, Some(reason), numbers));
        assert_eq!(satellite.0, Outcome::Unchanged);
        assert_eq!(publisher.paths().len(), asked + 2, "{reason:?}");
        let now = row(&server, "stella-st").await.unwrap();
        assert_eq!((&now.data_sha256, now.fetched_at), (&known.data_sha256, 1_760_000_000_000));
        assert!(now.checked_at > 1_760_000_000_000);
        assert_eq!(now.last_outcome, format!("{name}:{}", <&str>::from(reason)));
    }

    // Somebody who has looked at the table can accept that it shrank, but not that it is broken.
    publisher.answer_with(STELLA_DATA, text("[]"));
    assert_eq!(refresh_stella(&rbms, FORCED).await.1, Some(Reason::TooFewEntries));
    publisher.publish(STELLA_DATA, &entries(300));
    assert_eq!(refresh_stella(&rbms, NORMAL).await.1, Some(Reason::Shrank));
    assert_eq!(refresh_stella(&rbms, FORCED).await, (Outcome::Saved, None, Some([300, 0, 700, 0])));
    server.stop().await;
}

#[tokio::test]
async fn takes_only_whole_tables_as_the_first_copy() {
    let (server, publisher, rbms) = start("rbms_refresh_first").await;
    publisher.publish(STELLA_DATA, &entries(499));
    let expected = (Outcome::Rejected, Some(Reason::TooFewEntries), Some([499, 499, 0, 0]));
    assert_eq!(refresh_stella(&rbms, NORMAL).await, expected);
    assert_eq!(refresh_stella(&rbms, FORCED).await, expected);
    assert_eq!(row(&server, "stella-st").await, None);

    // A copy that cannot be read counts as none, but is only replaced by a whole table.
    publisher.publish(STELLA_DATA, &entries(500));
    refresh(&rbms, NORMAL).await;
    let broken = copy::compress(b"not json").unwrap();
    let break_copy = query!("UPDATE rbms_table_snapshot SET data_gz = ? WHERE table_id = 'stella-st'", broken);
    break_copy.execute(server.database()).await.unwrap();
    publisher.publish(STELLA_DATA, &entries(501));
    assert_eq!(refresh_stella(&rbms, NORMAL).await, (Outcome::Saved, None, Some([501, 501, 0, 0])));
    assert_eq!(row(&server, "stella-st").await.unwrap().entry_count, 501);
    server.stop().await;
}

#[tokio::test]
async fn changes_nothing_in_a_preview() {
    let (server, publisher, rbms) = start("rbms_refresh_preview").await;
    assert_eq!(refresh_stella(&rbms, PREVIEW).await, (Outcome::Saved, None, Some([600, 600, 0, 0])));
    assert_eq!(row(&server, "stella-st").await, None);
    refresh(&rbms, NORMAL).await;
    age(&server).await;
    let known = row(&server, "stella-st").await;
    for (content, outcome) in [
        (entries(600), Outcome::Unchanged),
        (entries(610), Outcome::Saved),
        (entries(10), Outcome::Rejected),
    ] {
        publisher.publish(STELLA_DATA, &content);
        assert_eq!(refresh_stella(&rbms, PREVIEW).await.0, outcome);
        assert_eq!(row(&server, "stella-st").await, known);
    }
    publisher.answer_with(STELLA_HEADER, Published::Redirect);
    assert_eq!(refresh_stella(&rbms, PREVIEW).await.0, Outcome::Failed);
    assert_eq!(row(&server, "stella-st").await, known);
    server.stop().await;
}

#[tokio::test]
async fn never_replaces_a_copy_that_it_has_not_seen() {
    let (server, publisher, rbms) = start("rbms_refresh_race").await;
    let (first, second) = tokio::join!(refresh(&rbms, NORMAL), refresh(&rbms, NORMAL));
    let mut outcomes = [first[0].0, second[0].0].map(<&str>::from);
    outcomes.sort_unstable();
    assert!(outcomes == ["saved", "unchanged"], "{outcomes:?}");

    let copy = NewCopy {
        source: &REMOTE_TABLES[0],
        data_url: "https://stellabms.xyz/st/score.json",
        header_sha256: &"0".repeat(64),
        data_sha256: &"1".repeat(64),
        header_gz: b"",
        data_gz: b"",
        entry_count: 1,
        level_count: 1,
        outcome: "saved",
        saved_at: Timestamp::now(),
    };
    let known = row(&server, "stella-st").await.unwrap();
    assert!(!copy::save(server.database(), &copy, None).await.unwrap());
    assert!(!copy::save(server.database(), &copy, Some(&"2".repeat(64))).await.unwrap());
    assert_eq!(row(&server, "stella-st").await.unwrap(), known);
    assert!(copy::save(server.database(), &copy, Some(&known.data_sha256)).await.unwrap());

    // What the database refuses only stops that table.
    let long_url = format!("/st/score.json?{}", "a".repeat(600));
    let mut header = stella_header();
    header["data_url"] = long_url.clone().into();
    publisher.publish(STELLA_HEADER, &header);
    publisher.answer_with(
        Box::leak(format!("/stellabms.xyz{long_url}").into_boxed_str()),
        Published::Content(200, entries(600).to_string().into()),
    );
    let [stella, satellite] = refresh(&rbms, NORMAL).await;
    assert_eq!(stella, (Outcome::Failed, Some(Reason::UnexpectedError), None));
    assert_eq!(satellite.0, Outcome::Unchanged);
    server.stop().await;
}
