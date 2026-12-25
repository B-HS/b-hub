use axum::extract::State;

use crate::{
    error::Result,
    extract::{Id, ValidQuery},
    response::{Page, Success},
    trender::{ReportDetail, ReportFilter, ReportItem, Trender},
};

pub async fn list(State(trender): State<Trender>, ValidQuery(filter): ValidQuery<ReportFilter>) -> Result<Page<ReportItem>> {
    let (items, total) = trender.reports(&filter).await?;
    Ok(Page {
        items,
        page: filter.page(),
        limit: filter.limit(),
        total,
    })
}

pub async fn show(State(trender): State<Trender>, Id(id): Id<i64>) -> Result<Success<ReportDetail>> {
    trender.report(id).await.map(Success)
}

#[cfg(test)]
mod tests {
    use axum::http::{StatusCode, header::CACHE_CONTROL};
    use serde_json::json;

    use crate::trender::testing::{Actor, TestServer};

    #[tokio::test]
    async fn lists_reports_starting_with_the_latest() {
        let server = TestServer::start("report_list").await;
        let answer = server.get(Actor::Nobody, "/api/trender/reports?scope=vendor&kind=weekly").await;
        assert_eq!(answer.status, StatusCode::OK);
        assert_eq!(answer.headers[CACHE_CONTROL], "public, max-age=0, must-revalidate");
        let report = json!({
            "id": 3,
            "kind": "weekly",
            "vendor": "google",
            "title": "Google weekly",
            "periodStart": "2026-11-03",
            "periodEnd": "2026-11-09",
        });
        let pagination = json!({ "page": 1, "limit": 20, "total": 1, "totalPages": 1 });
        assert_eq!(answer.body, json!({ "success": true, "data": [report], "pagination": pagination }));

        // The first two reports were created at the same time.
        for (query, total, expected) in [
            ("", 3, [5, 2, 1].as_slice()),
            ("scope=&kind=&lang=&page=&limit=", 3, &[5, 2, 1]),
            ("scope=general&limit=100", 3, &[5, 2, 1]),
            ("kind=daily", 2, &[5, 1]),
            ("kind=weekly&lang=ko", 1, &[2]),
            ("kind=weekly&lang=ja", 0, &[]),
            ("limit=2", 3, &[5, 2]),
            ("limit=2&page=2", 3, &[1]),
            ("limit=100&page=4294967295", 3, &[]),
            ("scope=vendor", 2, &[4, 3]),
            ("scope=vendor&lang=ko", 0, &[]),
        ] {
            let answer = server.get(Actor::Nobody, &format!("/api/trender/reports?{query}")).await;
            assert_eq!(answer.status, StatusCode::OK, "{query}");
            let reports = answer.body["data"].as_array().unwrap();
            let ids: Vec<_> = reports.iter().map(|report| report["id"].as_i64().unwrap()).collect();
            assert_eq!(ids, expected, "{query}");
            assert_eq!(answer.body["pagination"]["total"], total, "{query}");
        }

        for query in [
            "scope=all",
            "scope=google",
            "kind=monthly",
            "lang=fr",
            "page=0",
            "page=a",
            "limit=0",
            "limit=101",
        ] {
            let answer = server.get(Actor::Nobody, &format!("/api/trender/reports?{query}")).await;
            assert_eq!(answer.status, StatusCode::BAD_REQUEST, "{query}");
            assert_eq!(answer.body["error"]["code"], "VALIDATION_ERROR", "{query}");
        }
        server.stop().await;
    }

    #[tokio::test]
    async fn shows_a_report_with_the_articles_it_cites() {
        let server = TestServer::start("report_detail").await;
        let answer = server.get(Actor::Nobody, "/api/trender/reports/1").await;
        assert_eq!(answer.status, StatusCode::OK);
        assert_eq!(answer.headers[CACHE_CONTROL], "public, max-age=0, must-revalidate");
        let report = json!({
            "id": 1,
            "kind": "daily",
            "vendor": null,
            "title": "일간 리포트",
            "periodStart": "2026-11-02",
            "periodEnd": "2026-11-02",
            "markdown": "# 요약\n\n첫 소식 [#1], 다음 소식 [#2][#5]",
            "citations": [{ "number": 1, "articleId": 1 }, { "number": 2, "articleId": 3 }, { "number": 5, "articleId": 2 }],
        });
        assert_eq!(answer.body, json!({ "success": true, "data": report }));
        let answer = server.get(Actor::Nobody, "/api/trender/reports/2").await;
        assert_eq!(answer.body["data"]["citations"], json!([]));

        for (id, status, code) in [
            ("99", StatusCode::NOT_FOUND, "TRENDER_REPORT_NOT_FOUND"),
            ("-1", StatusCode::NOT_FOUND, "TRENDER_REPORT_NOT_FOUND"),
            ("abc", StatusCode::BAD_REQUEST, "VALIDATION_ERROR"),
        ] {
            let answer = server.get(Actor::Nobody, &format!("/api/trender/reports/{id}")).await;
            assert_eq!(answer.status, status, "{id}");
            assert_eq!(answer.body["error"]["code"], code, "{id}");
        }
        server.stop().await;
    }
}
