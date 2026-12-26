use axum::extract::State;

use crate::{
    iidx::{Iidx, Result, Sitemap},
    response::Success,
};

/// The server that draws the pages asks for this. It keeps the answer for a while.
pub async fn show(State(iidx): State<Iidx>) -> Result<Success<Sitemap>> {
    iidx.sitemap().await.map(Success)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::iidx::testing::{IidxServer, Request};

    #[tokio::test]
    async fn lists_what_changed_last_first() {
        let server = IidxServer::start("iidx_sitemap").await;
        let show = async || server.send(&Request::get("/sitemap")).await.body["data"].clone();
        assert_eq!(show().await, json!({ "posts": [], "profiles": [] }));
        server
            .run(
                "UPDATE iidx_profile SET is_public = handle <> 'free';
                 INSERT INTO iidx_record_revision (account_id, revision, updated_at) VALUES
                     ('0a000000-0000-4000-8000-000000000001', 1, '2026-02-01'), ('0a000000-0000-4000-8000-000000000003', 1, '2025-12-31');
                 INSERT INTO iidx_post (id, author_id, kind, title, content, created_at, updated_at) VALUES
                     ('1', '0a000000-0000-4000-8000-000000000001', 'notice', '', '{}', '2026-01-01', '2026-01-01'),
                     ('2', '0a000000-0000-4000-8000-000000000002', 'general', '', '{}', '2026-01-01', '2026-01-01'),
                     ('3', '0a000000-0000-4000-8000-000000000001', 'general', '', '{}', '2025-01-01', '2026-01-02'),
                     ('4', '0a000000-0000-4000-8000-000000000004', 'general', '', '{}', '2025-01-01', '2026-01-09')",
            )
            .await;
        let expected = json!({
            "posts": [
                { "id": "3", "updatedAt": "2026-01-02T00:00:00.000Z" },
                { "id": "2", "updatedAt": "2026-01-01T00:00:00.000Z" },
                { "id": "1", "updatedAt": "2026-01-01T00:00:00.000Z" },
            ],
            // The order is that of the profiles alone, while the times are also those of the records.
            "profiles": [
                { "handle": "admin", "updatedAt": "2026-01-03T00:00:00.000Z" },
                { "handle": "owner", "updatedAt": "2026-02-01T00:00:00.000Z" },
            ],
        });
        assert_eq!(show().await, expected);
        server.stop().await;
    }
}
