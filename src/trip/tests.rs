use serde_json::{Value, json};

use super::{
    change::Change,
    comment::NewComment,
    content::{Destination, EditedDay},
    input::{Checked, Fields, INVALID, Input, list, uuid},
    lifecycle::NewTrip,
    member::Invitation,
    post::{NewPost, PostContent, excerpt},
    profile::{PictureUpdate, ProfileUpdate, read_username},
    record::Edited,
    report::NewReport,
    share::ShareRequest,
    template::Template,
};
use crate::golden;

fn written<T: serde::Serialize>(read: Checked<T>) -> Checked<Value> {
    read.map(|value| serde_json::to_value(value).unwrap())
}

/// Reads a value like the schema of that name.
fn read(schema: &str, value: &Value) -> Checked<Value> {
    match schema {
        "tripBasicsFormSchema" => written(Change::basics(value)),
        "tripCreateSchema" => written(NewTrip::read(value)),
        "destinationListSchema" => written(list::<Edited<Destination>>(value, 0..=20)),
        "flightListSchema" => written(Change::flights(value)),
        "lodgingListSchema" => written(Change::lodgings(value)),
        "sidebarSchema" => written(Change::sidebar(value)),
        "bookingListSchema" => written(Change::bookings(value)),
        "infoSectionListSchema" => written(Change::info_sections(value)),
        "scheduleKindsSaveSchema" => written(Change::schedule_kinds(value)),
        "dayInputSchema" => written(EditedDay::read(value)),
        "shareSettingsSchema" => written(ShareRequest::read(value)),
        // The email is written in small letters right away, which the original does later.
        "memberInviteSchema" => Invitation::read(value).map(|_| value.clone()),
        "tripIdSchema" => value.as_str().ok_or(INVALID).and_then(uuid).map(Value::from),
        "tripTemplateSchema" => written(Template::read(value)),
        "postCreateSchema" => written(NewPost::read(value)),
        "postUpdateSchema" => written(PostContent::read(value)),
        "commentCreateSchema" => written(NewComment::read(value)),
        "reportCreateSchema" => written(NewReport::read(value)),
        _ => panic!("{schema} is unknown"),
    }
}

#[test]
fn reads_forms_and_templates_like_the_original() {
    let files = [
        include_str!("../../tools/compare/golden/trip/forms.json"),
        include_str!("../../tools/compare/golden/trip/templates.json"),
        include_str!("../../tools/compare/golden/trip/community-forms.json"),
    ];
    let mut differences = Vec::new();
    for (case, expected) in files.into_iter().flat_map(golden::cases) {
        let (schema, value) = (case["schema"].as_str().unwrap(), &case["value"]);
        let outcome = match read(schema, value) {
            Ok(read) => json!({ "value": read }),
            Err(issue) => json!({ "issue": issue.0 }),
        };
        if outcome != expected {
            differences.push(format!("{case}: {outcome} is not {expected}"));
        }
    }
    assert!(differences.is_empty(), "{}", differences.join("\n"));
}

#[test]
fn reads_usernames_like_the_original() {
    for (username, expected) in golden::cases(include_str!("../../tools/compare/golden/trip/usernames.json")) {
        let body = json!({ "username": username });
        let outcome = match read_username(Fields::of(&body).unwrap()) {
            Ok(read) => json!({ "value": read }),
            Err(issue) => json!({ "issue": issue.0 }),
        };
        assert_eq!(outcome, expected, "{username}");
    }
}

#[test]
fn reads_profiles_like_the_original() {
    let write = |ProfileUpdate { name, bio, avatar, banner }| {
        let mut written = json!({ "name": name, "bio": bio });
        for (field, picture) in [("avatarUploadId", avatar), ("bannerUploadId", banner)] {
            match picture {
                PictureUpdate::Keep => {}
                PictureUpdate::Remove => written[field] = Value::Null,
                PictureUpdate::Replace(id) => written[field] = id.into(),
            }
        }
        written
    };
    for (profile, expected) in golden::cases(include_str!("../../tools/compare/golden/trip/profile-forms.json")) {
        let outcome = match ProfileUpdate::read(&profile) {
            Ok(read) => json!({ "value": write(read) }),
            Err(issue) => json!({ "issue": issue.0 }),
        };
        assert_eq!(outcome, expected, "{profile}");
    }
}

#[test]
fn shortens_posts_like_the_original() {
    for (body, expected) in golden::cases(include_str!("../../tools/compare/golden/trip/excerpts.json")) {
        assert_eq!(excerpt(&body), expected, "{body}");
    }
}

#[test]
fn does_not_take_other_values_for_the_fields_of_a_trip() {
    let value = json!({ "liked": 1 });
    assert_eq!(Fields::of(&value).unwrap().flag("liked"), Err(INVALID));
}
