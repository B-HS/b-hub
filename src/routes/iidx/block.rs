use axum::extract::State;

use super::segment::Segment;
use crate::{
    iidx::{
        BlockList, Iidx, Result,
        extract::{IidxViewer, IidxWriter},
    },
    response::Success,
};

pub async fn list(State(iidx): State<Iidx>, viewer: IidxViewer) -> Result<Success<BlockList>> {
    iidx.blocks(&viewer.account.id).await.map(Success)
}

pub async fn add(State(iidx): State<Iidx>, IidxWriter(viewer): IidxWriter, Segment(handle): Segment) -> Result<Success<BlockList>> {
    iidx.set_block(&viewer.account.id, &handle, true).await.map(Success)
}

pub async fn remove(State(iidx): State<Iidx>, IidxWriter(viewer): IidxWriter, Segment(handle): Segment) -> Result<Success<BlockList>> {
    iidx.set_block(&viewer.account.id, &handle, false).await.map(Success)
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use crate::iidx::testing::{IidxServer, Request};

    #[tokio::test]
    async fn blocks_somebody_once() {
        let server = IidxServer::start("iidx_blocks").await;
        server
            .run("UPDATE iidx_profile SET avatar_key = 'avatar/1.png' WHERE handle = 'free'")
            .await;
        let list = async |session: &str| server.send(&Request::get("/blocks").session(session)).await.body["data"].clone();
        let change = async |request: Request| server.send(&request.session("hub-owner").on_page()).await;
        let free = json!({ "handle": "free", "name": "Free \"User\"", "avatarUrl": "/api/files/avatar/1.png" });
        // Nobody has to have a public profile for this.
        for _ in 0..2 {
            assert_eq!(change(Request::put("/blocks/free")).await.body["data"], json!({ "users": [free] }));
        }
        assert_eq!(list("hub-admin").await, json!({ "users": [] }));
        server.run("UPDATE iidx_block SET created_at = created_at - INTERVAL 1 DAY").await;
        let both = change(Request::put("/blocks/admin")).await.body["data"].clone();
        let handles: Vec<&Value> = both["users"].as_array().unwrap().iter().map(|user| &user["handle"]).collect();
        assert_eq!(handles, ["admin", "free"]);
        assert_eq!(list("hub-owner").await, both);
        for request in [Request::put, Request::delete] {
            for (handle, expected) in [
                ("owner", (400, "VALIDATION_ERROR", "자기 자신은 차단할 수 없습니다.")),
                ("A!", (400, "VALIDATION_ERROR", "핸들 형식이 올바르지 않습니다.")),
                ("missing", (404, "USER_NOT_FOUND", "사용자를 찾을 수 없습니다.")),
            ] {
                let answer = change(request(&format!("/blocks/{handle}"))).await;
                let message = answer.body["error"]["message"].as_str().unwrap();
                assert_eq!((answer.status, answer.code(), message), expected);
            }
        }
        for _ in 0..2 {
            let left = change(Request::delete("/blocks/free")).await.body["data"].clone();
            assert_eq!(left["users"].as_array().unwrap().len(), 1);
        }
        for _ in 0..10 {
            let first = Request::put("/blocks/admin").on_page().session("hub-owner");
            let second = Request::put("/blocks/owner").on_page().session("hub-admin");
            let (first, second) = tokio::join!(server.send(&first), server.send(&second));
            assert_eq!((first.status, second.status), (200, 200));
            server.run("DELETE FROM iidx_block").await;
        }
        server.stop().await;
    }
}
