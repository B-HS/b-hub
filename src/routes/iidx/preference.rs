use axum::extract::State;

use crate::{
    iidx::{
        Display, Iidx, IidxError, Preferences, Result,
        extract::{IidxJson, IidxViewer, IidxWriter},
    },
    response::Success,
};

pub async fn show(State(iidx): State<Iidx>, viewer: IidxViewer) -> Result<Success<Preferences>> {
    let preferences = iidx.preferences(&viewer.account.id).await;
    preferences
        .map(Success)
        .map_err(|error| error.or_unavailable(IidxError::PreferencesUnavailable))
}

pub async fn save(
    State(iidx): State<Iidx>,
    IidxWriter(viewer): IidxWriter,
    IidxJson(preferences): IidxJson<Display>,
) -> Result<Success<Preferences>> {
    let saved = iidx.save_preferences(&viewer.account.id, preferences).await;
    saved
        .map(Success)
        .map_err(|error| error.or_unavailable(IidxError::PreferencesUnavailable))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::iidx::testing::{ADMIN, IidxServer, OWNER, Request};

    #[tokio::test]
    async fn remembers_how_the_table_looks() {
        let server = IidxServer::start("iidx_preferences").await;
        let show = async |session: &str| {
            let request = Request::get("/preferences/display").session(session);
            server.send(&request).await.body["data"].to_string()
        };
        let expected = |id: &str, version: &str, opacity: u8| {
            json!({ "userId": id, "preferences": { "versionDisplay": version, "logoOpacity": opacity } }).to_string()
        };
        assert_eq!(show("hub-owner").await, expected(OWNER, "logo", 10));
        for (version, opacity) in [("title", 55), ("logo", 0), ("title", 100)] {
            let body = json!({ "versionDisplay": version, "logoOpacity": opacity });
            let request = Request::patch("/preferences/display").session("hub-owner").on_page().json(body);
            assert_eq!(
                server.send(&request).await.body["data"].to_string(),
                expected(OWNER, version, opacity)
            );
            assert_eq!(show("hub-owner").await, expected(OWNER, version, opacity));
        }
        assert_eq!(show("hub-admin").await, expected(ADMIN, "logo", 10));
        server.stop().await;
    }
}
