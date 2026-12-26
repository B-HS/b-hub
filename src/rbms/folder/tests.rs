//! What the original server decided about the same input, and what happens when several changes come at once.

use futures_util::future::join_all;
use garde::Validate;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use super::{input::*, *};
use crate::{
    golden,
    rbms::{extract::parse, testing::GameServer},
};

const OWNER: &str = "rbms-user-owner";
const STRANGER: &str = "rbms-user-free";
const AT_ONCE: usize = 12;

fn md5(number: usize) -> String {
    format!("{number:032x}")
}

fn item(number: usize) -> NewFolderItem {
    NewFolderItem {
        md5: md5(number),
        title: format!("title {number}"),
        ..NewFolderItem::default()
    }
}

fn items(numbers: impl IntoIterator<Item = usize>) -> Vec<NewFolderItem> {
    numbers.into_iter().map(item).collect()
}

fn content(numbers: impl IntoIterator<Item = usize>) -> FolderContent {
    FolderContent {
        items: items(numbers),
        ..FolderContent::default()
    }
}

impl NewFolderItem {
    fn as_original(&self) -> Value {
        json!({ "md5": self.md5, "sha256": self.sha256.as_deref().unwrap_or_default(), "title": self.title, "artist": self.artist, "note": self.note })
    }
}

/// Leaves out what the original leaves out.
fn without_nulls(mut fields: Value) -> Value {
    fields.as_object_mut().unwrap().retain(|_, value| !value.is_null());
    fields
}

fn read<T: DeserializeOwned + Validate<Context = ()>>(body: &Value, show: impl Fn(&T) -> Value) -> Value {
    match parse::<T>(body.to_string().as_bytes()) {
        Ok(input) => json!({ "data": show(&input) }),
        Err(error) => json!({ "field": error.field().unwrap() }),
    }
}

#[test]
fn reads_what_the_original_reads() {
    let list = |items: &[NewFolderItem]| items.iter().map(NewFolderItem::as_original).collect::<Value>();
    for (input, mut output) in golden::cases(include_str!("../../../tools/compare/golden/rbms/folder-input.json")) {
        let mut body = input["body"].clone();
        if let Some(times) = input["times"].as_u64() {
            let entries = body.as_object_mut().unwrap().values_mut().next().unwrap();
            *entries = vec![entries[0].clone(); usize::try_from(times).unwrap()].into();
        }
        let mut found = match input["schema"].as_str().unwrap() {
            "folderCreateSchema" => read(&body, |new: &NewFolder| json!({ "name": new.name, "description": new.description })),
            "folderUpdateSchema" => {
                let found = read(&body, |text: &FolderText| {
                    without_nulls(json!({ "name": text.name, "description": text.description }))
                });
                let is_empty = found["data"] == json!({});
                if is_empty {
                    json!({ "field": FolderText::default().check().unwrap_err().field() })
                } else {
                    found
                }
            }
            "folderOrderSchema" => read(&body, |order: &FolderOrder| json!({ "folder_ids": order.folder_ids })),
            "folderItemsAddSchema" => read(&body, |added: &AddedItems| json!({ "items": list(&added.items) })),
            "folderItemsRemoveSchema" => read(&body, |removed: &RemovedItems| json!({ "md5s": removed.md5s })),
            "folderItemsReplaceSchema" => read(&body, |content: &FolderContent| {
                without_nulls(json!({
                    "items": list(&content.items),
                    "base_updated_at": content.base_updated_at,
                    "name": content.name,
                    "description": content.description,
                }))
            }),
            schema => panic!("unknown schema {schema}"),
        };
        if input.get("times").is_some() {
            found.as_object_mut().unwrap().remove("data");
        }
        // JavaScript has a single kind of number.
        if let Some(base) = output.pointer_mut("/data/base_updated_at") {
            *base = base.as_i64().unwrap().into();
        }
        assert_eq!(found, output, "{input}");
    }
}

#[test]
fn refuses_text_that_only_javascript_reads() {
    let is_read = |body: &str| parse::<NewFolder>(body.as_bytes()).is_ok();
    assert!(is_read(r#"{ "name": "a", "description": "b" }"#));
    for body in [
        r#"{ "name": "a", "name": "b" }"#,
        r#"{ "name": "a\ud800" }"#,
        r#"{ "name": "a", "description": "\ud800" }"#,
    ] {
        assert!(!is_read(body), "{body}");
    }
}

#[test]
fn describes_charts_like_the_original() {
    let text = |value: &Value, name: &str| value[name].as_str().unwrap().to_owned();
    for (input, output) in golden::cases(include_str!("../../../tools/compare/golden/rbms/folder-text.json")) {
        let sent = &input["input"];
        let new = NewFolderItem {
            md5: md5(1),
            sha256: Some(text(sent, "sha256")).filter(|sha256| !sha256.is_empty()),
            title: text(sent, "title"),
            artist: text(sent, "artist"),
            note: "note".to_owned(),
        };
        let played = input.get("chart").map(|chart| PlayedChart {
            md5: md5(1),
            sha256: text(chart, "sha256"),
            title: text(chart, "title"),
            artist: text(chart, "artist"),
        });
        let listed = input.get("table").map(|table| ChartText {
            title: table["title"].as_str().unwrap(),
            artist: table["artist"].as_str().unwrap(),
        });
        let described = describe(&new, played.as_ref(), listed);
        assert_eq!((described.md5, described.note), (md5(1), "note".to_owned()));
        let described = json!({ "sha256": described.sha256, "title": described.title, "artist": described.artist });
        assert_eq!(described, output, "{input}");
    }
}

#[test]
fn every_change_is_later_than_the_one_before() {
    for (input, output) in golden::cases(include_str!("../../../tools/compare/golden/rbms/folder-time.json")) {
        let time = |name: &str| input[name].as_i64().unwrap();
        assert_eq!(output, next_time(time("now"), time("previous")), "{input}");
    }
}

/// The outcome of a change as others see it.
fn code<T>(outcome: Result<T>) -> Option<Code> {
    outcome.err().map(|error| error.code())
}

#[tokio::test]
async fn nobody_gets_more_than_fits() {
    let server = GameServer::start("rbms_folder_limits").await;
    let rbms = server.rbms();
    let first = rbms.create_folder(OWNER, "first", "").await.unwrap();
    for start in (0..1998).step_by(500) {
        rbms.add_to_folder(OWNER, &first, items(start..(start + 500).min(1998)))
            .await
            .unwrap();
    }

    // Each of these fits, but not all of them together.
    let adding = (0..6).map(|number| rbms.add_to_folder(OWNER, &first, items([9000 + number])));
    let outcomes: Vec<_> = join_all(adding).await.into_iter().map(code).collect();
    assert_eq!(outcomes.iter().filter(|code| code.is_none()).count(), 2, "{outcomes:?}");
    assert_eq!(
        outcomes.iter().filter(|code| **code == Some(Code::IrFolderLimitExceeded)).count(),
        4
    );
    let folder = rbms.folder(OWNER, &first, None).await.unwrap().unwrap();
    assert_eq!((folder.summary.item_count, folder.items.len()), (2000, 2000));
    assert_eq!(
        code(rbms.add_to_folder(OWNER, &first, items([0, 9999, 10000])).await),
        Some(Code::IrFolderLimitExceeded)
    );
    // What is there already takes no more room.
    let change = rbms.add_to_folder(OWNER, &first, items([0, 0, 1])).await.unwrap();
    assert_eq!((change.added, change.skipped, change.updated_at), (0, 3, folder.summary.updated_at));

    // The charts of a player are counted by what the folders say.
    let second = rbms.create_folder(OWNER, "second", "").await.unwrap();
    sqlx::query!("UPDATE rbms_user_folder SET item_count = 19999 WHERE id = ?", first)
        .execute(server.database())
        .await
        .unwrap();
    assert_eq!(
        code(rbms.add_to_folder(OWNER, &second, items([1, 2])).await),
        Some(Code::IrFolderLimitExceeded)
    );
    assert_eq!(
        code(rbms.replace_folder(OWNER, &second, &content([1, 2])).await),
        Some(Code::IrFolderLimitExceeded)
    );
    rbms.replace_folder(OWNER, &second, &content([1])).await.unwrap();
    rbms.replace_folder(OWNER, &second, &content([2])).await.unwrap();

    // Of the folders that are created at once, only as many as fit.
    let creating = (0..60).map(|number| async move { rbms.create_folder(OWNER, &format!("folder {number}"), "").await });
    let outcomes: Vec<_> = join_all(creating).await.into_iter().map(code).collect();
    assert_eq!(outcomes.iter().filter(|code| code.is_none()).count(), 48, "{outcomes:?}");
    assert_eq!(
        outcomes.iter().filter(|code| **code == Some(Code::IrFolderLimitExceeded)).count(),
        12
    );
    let folders = rbms.folders(OWNER).await.unwrap();
    assert!((0..50).eq(folders.iter().map(|folder| folder.position)), "{folders:?}");
    // Somebody else still can.
    rbms.create_folder(STRANGER, "first", "").await.unwrap();
    server.stop().await;
}

#[tokio::test]
async fn changes_at_once_do_not_lose_each_other() {
    let server = GameServer::start("rbms_folder_races").await;
    let rbms = server.rbms();
    let folder_id = &rbms.create_folder(OWNER, "races", "").await.unwrap();

    let adding = (0..AT_ONCE).map(|_| rbms.add_to_folder(OWNER, folder_id, items([1])));
    let changes: Vec<_> = join_all(adding).await.into_iter().map(Result::unwrap).collect();
    assert_eq!(changes.iter().map(|change| change.added).sum::<usize>(), 1);
    assert_eq!(changes.iter().map(|change| change.skipped).sum::<usize>(), AT_ONCE - 1);

    let adding = (0..AT_ONCE).map(|number| rbms.add_to_folder(OWNER, folder_id, items([100 + number])));
    let changes: Vec<_> = join_all(adding).await.into_iter().map(Result::unwrap).collect();
    let times: HashSet<i64> = changes.iter().map(|change| change.updated_at).collect();
    assert_eq!(times.len(), AT_ONCE);
    let folder = rbms.folder(OWNER, folder_id, None).await.unwrap().unwrap();
    assert_eq!(folder.summary.updated_at, times.into_iter().max().unwrap());
    let positions = sqlx::query_scalar!(
        "SELECT position FROM rbms_user_folder_item WHERE folder_id = ? ORDER BY position",
        folder_id
    );
    assert!((0..=12).eq(positions.fetch_all(server.database()).await.unwrap()));

    // Everything else at the same time as well.
    let mixed = (0..AT_ONCE).map(|number| async move {
        let renamed = FolderText {
            description: Some(number.to_string()),
            ..FolderText::default()
        };
        let removed = [md5(100 + number)];
        let changed = tokio::join!(
            rbms.add_to_folder(OWNER, folder_id, items([200 + number])),
            rbms.remove_from_folder(OWNER, folder_id, &removed),
            rbms.rename_folder(OWNER, folder_id, &renamed),
        );
        [
            changed.0.unwrap().updated_at,
            changed.1.unwrap().updated_at,
            changed.2.unwrap().updated_at,
        ]
    });
    let times: Vec<i64> = join_all(mixed).await.into_flattened();
    assert_eq!(times.iter().collect::<HashSet<_>>().len(), 3 * AT_ONCE);
    let folder = rbms.folder(OWNER, folder_id, None).await.unwrap().unwrap();
    assert_eq!((folder.summary.item_count, folder.items.len()), (13, 13));
    assert_eq!(times.into_iter().max(), Some(folder.summary.updated_at));

    // Of those who have changed the same version, one wins.
    let replacing = (0..AT_ONCE).map(|number| {
        let content = FolderContent {
            base_updated_at: Some(folder.summary.updated_at),
            ..content([500 + number])
        };
        async move { rbms.replace_folder(OWNER, folder_id, &content).await }
    });
    let outcomes: Vec<_> = join_all(replacing).await.into_iter().map(code).collect();
    assert_eq!(outcomes.iter().filter(|code| code.is_none()).count(), 1, "{outcomes:?}");
    assert_eq!(
        outcomes.iter().filter(|code| **code == Some(Code::IrFolderConflict)).count(),
        AT_ONCE - 1
    );
    assert_eq!(rbms.folder(OWNER, folder_id, None).await.unwrap().unwrap().items.len(), 1);
    server.stop().await;
}

#[tokio::test]
async fn times_grow_even_when_the_clock_goes_back() {
    let server = GameServer::start("rbms_folder_times").await;
    let rbms = server.rbms();
    let first = rbms.create_folder(OWNER, "first", "").await.unwrap();
    let second = rbms.create_folder(OWNER, "second", "").await.unwrap();
    let mut last = 4_000_000_000_000;
    sqlx::query!("UPDATE rbms_user_folder SET updated_at = ?", last)
        .execute(server.database())
        .await
        .unwrap();

    let text = FolderText {
        name: Some("renamed".to_owned()),
        ..FolderText::default()
    };
    let mut check = |time: i64| {
        assert_eq!(time, last + 1);
        last = time;
    };
    check(rbms.rename_folder(OWNER, &first, &text).await.unwrap().updated_at);
    check(rbms.add_to_folder(OWNER, &first, items([1, 2])).await.unwrap().updated_at);
    check(rbms.remove_from_folder(OWNER, &first, &[md5(1)]).await.unwrap().updated_at);
    check(rbms.replace_folder(OWNER, &first, &content([3])).await.unwrap().updated_at);
    let ordered = rbms.order_folders(OWNER, &[second.clone(), first.clone()]).await.unwrap();
    check(ordered.iter().find(|folder| folder.id == first).unwrap().updated_at);
    // Nothing has moved, and nothing was taken out.
    let same = rbms.order_folders(OWNER, &[second.clone(), first.clone()]).await.unwrap();
    assert_eq!(same, ordered);
    let change = rbms.remove_from_folder(OWNER, &first, &[md5(1)]).await.unwrap();
    assert_eq!((change.removed, change.updated_at), (0, last));
    server.stop().await;
}
