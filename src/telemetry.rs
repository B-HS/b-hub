use std::error::Error;

use axum::{
    extract::{MatchedPath, Request},
    http::{Method, StatusCode},
};
use opentelemetry::{
    KeyValue,
    propagation::TextMapPropagator,
    trace::{Status, TraceContextExt, TracerProvider},
};
use opentelemetry_appender_tracing::layer::OpenTelemetryTracingBridge;
use opentelemetry_http::HeaderExtractor;
use opentelemetry_otlp::{LogExporter, SpanExporter};
use opentelemetry_sdk::{Resource, logs::SdkLoggerProvider, propagation::TraceContextPropagator, trace::SdkTracerProvider};
use tracing::{Span, Subscriber};
use tracing_opentelemetry::OpenTelemetrySpanExt;
use tracing_subscriber::{
    Layer,
    filter::{LevelFilter, filter_fn},
    registry::LookupSpan,
};
use url::Url;

use crate::config::optional;

const TRACER: &str = "hub";
/// Calendar applications use the last four.
const METHODS: [&str; 11] = [
    "GET",
    "HEAD",
    "POST",
    "PUT",
    "PATCH",
    "DELETE",
    "OPTIONS",
    "PROPFIND",
    "PROPPATCH",
    "REPORT",
    "MKCALENDAR",
];
/// What OpenTelemetry calls all other methods.
const UNKNOWN_METHOD: &str = "_OTHER";

/// Sends what requests did, and what went wrong meanwhile, to a server for OpenTelemetry. Where that is and what it asks for is in the
/// environment variables that all programs with OpenTelemetry share.
pub struct Telemetry {
    traces: SdkTracerProvider,
    logs: SdkLoggerProvider,
}

impl Telemetry {
    /// Sends nothing unless the address of a server is set. This must not run inside of a runtime, because what it starts has its own.
    pub fn from_env() -> Result<Option<Self>, Box<dyn Error>> {
        if optional::<Url>("OTEL_EXPORTER_OTLP_ENDPOINT")?.is_none() {
            return Ok(None);
        }
        let resource = Resource::builder().build();
        Ok(Some(Self {
            traces: SdkTracerProvider::builder()
                .with_batch_exporter(SpanExporter::builder().with_http().build()?)
                .with_resource(resource.clone())
                .build(),
            logs: SdkLoggerProvider::builder()
                .with_batch_exporter(LogExporter::builder().with_http().build()?)
                .with_resource(resource)
                .build(),
        }))
    }

    /// Records requests. This and [`Telemetry::log_layer`] have to be added one by one: as one layer, the filter of the logs would hold
    /// for both.
    pub fn span_layer<S: Subscriber + for<'a> LookupSpan<'a> + Send + Sync>(&self) -> impl Layer<S> + use<S> {
        let own_spans = filter_fn(|metadata| metadata.is_span() && metadata.target().starts_with(env!("CARGO_CRATE_NAME")));
        tracing_opentelemetry::layer()
            .with_location(false)
            .with_target(false)
            .with_threads(false)
            .with_tracked_inactivity(false)
            .with_tracer(self.traces.tracer(TRACER))
            .with_filter(own_spans)
    }

    /// Records what went wrong, with the request that it happened in.
    pub fn log_layer<S: Subscriber + for<'a> LookupSpan<'a> + Send + Sync>(&self) -> impl Layer<S> + use<S> {
        OpenTelemetryTracingBridge::new(&self.logs).with_filter(LevelFilter::WARN)
    }

    /// Sends what is left. Nobody would notice a failure anymore.
    pub fn finish(&self) {
        drop(self.traces.shutdown());
        drop(self.logs.shutdown());
    }
}

/// Makes a span that just began part of the trace that the request belongs to, and names it after the route.
pub fn follow_trace(span: &Span, request: &Request) {
    let sender = TraceContextPropagator::new().extract(&HeaderExtractor(request.headers()));
    // Without a server for telemetry there is nothing to follow.
    drop(span.set_parent(sender));

    let context = span.context();
    let recorded = context.span();
    let method = known_method(request.method());
    recorded.set_attribute(KeyValue::new("http.request.method", method));
    let Some(route) = request.extensions().get::<MatchedPath>() else {
        return recorded.update_name(method);
    };
    recorded.set_attribute(KeyValue::new("http.route", route.as_str().to_owned()));
    recorded.update_name(format!("{method} {}", route.as_str()));
}

/// Ends what is known of a request with its answer. Only failures of the server count as errors.
pub fn end_trace(span: &Span, status: StatusCode) {
    let context = span.context();
    let recorded = context.span();
    recorded.set_attribute(KeyValue::new("http.response.status_code", i64::from(status.as_u16())));
    if status.is_server_error() {
        recorded.set_attribute(KeyValue::new("error.type", status.as_str().to_owned()));
        recorded.set_status(Status::error(""));
    }
    // Work that goes on after the answer belongs to the same span, which would seem to take as long as that.
    recorded.end();
}

/// Names have to repeat to be counted, but whoever sends a request can make up a method.
fn known_method(method: &Method) -> &'static str {
    METHODS
        .into_iter()
        .find(|known| method.as_str() == *known)
        .unwrap_or(UNKNOWN_METHOD)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use axum::{Router, middleware::from_fn_with_state, routing::get};
    use opentelemetry::trace::SpanKind;
    use opentelemetry_sdk::{
        logs::InMemoryLogExporter,
        trace::{InMemorySpanExporter, SpanData},
    };
    use tokio::runtime;
    use tracing::{Dispatch, Instrument};
    use tracing_subscriber::{layer::SubscriberExt, registry};

    use super::*;
    use crate::{AppState, middleware::log_capture, testing::config};

    const TRACE: &str = "0af7651916cd43dd8448eb211c80319c";
    const CALLER: &str = "b7ad6b7169203331";
    const LONG: Duration = Duration::from_secs(60);

    fn attribute(span: &SpanData, name: &str) -> Option<String> {
        let found = span.attributes.iter().find(|attribute| attribute.key.as_str() == name)?;
        Some(found.value.to_string())
    }

    async fn working_on() -> &'static str {
        tokio::spawn(async { tokio::time::sleep(LONG).await }.in_current_span());
        "a post"
    }

    async fn failing() -> StatusCode {
        tracing::info!("not worth sending");
        tracing::error!("trouble");
        StatusCode::BAD_GATEWAY
    }

    #[test]
    fn follows_the_trace_of_the_caller() {
        let (spans, logs) = (InMemorySpanExporter::default(), InMemoryLogExporter::default());
        let telemetry = Telemetry {
            traces: SdkTracerProvider::builder().with_simple_exporter(spans.clone()).build(),
            logs: SdkLoggerProvider::builder().with_simple_exporter(logs.clone()).build(),
        };
        // With a single subscriber, whichever thread comes to a span first decides for all whether it is recorded, and other tests have none.
        let _another = Dispatch::new(registry());
        // What is set here only counts on this thread.
        let _subscriber = tracing::subscriber::set_default(registry().with(telemetry.span_layer()).with(telemetry.log_layer()));
        let runtime = runtime::Builder::new_current_thread().enable_all().build().unwrap();
        runtime.block_on(async {
            let state = AppState::new(config("mysql://root@127.0.0.1:1/none".to_owned())).unwrap();
            let router = Router::new()
                .route("/api/blog/posts/{id}", get(working_on))
                .route("/api/mail/{id}", get(failing))
                .fallback(async || StatusCode::NOT_FOUND)
                .layer(from_fn_with_state(state.clone(), log_capture))
                .with_state(state);
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let address = format!("http://{}", listener.local_addr().unwrap());
            tokio::spawn(axum::serve(listener, router).into_future());
            let client = reqwest::Client::new();
            let ask = |method: &str, path: &str| {
                let method = reqwest::Method::from_bytes(method.as_bytes()).unwrap();
                client.request(method, format!("{address}{path}?token=secret-query"))
            };
            let traced = |is_kept| format!("00-{TRACE}-{CALLER}-0{}", u8::from(is_kept));
            ask("GET", "/api/blog/posts/1")
                .header("traceparent", traced(true))
                .send()
                .await
                .unwrap();
            ask("GET", "/api/blog/posts/2")
                .header("traceparent", traced(false))
                .send()
                .await
                .unwrap();
            ask("GET", "/api/mail/1").send().await.unwrap();
            ask("MADEUP", "/made/up").send().await.unwrap();
        });

        let spans = spans.get_finished_spans().unwrap();
        let names: Vec<_> = spans.iter().map(|span| span.name.as_ref()).collect();
        // The caller did not keep the second one, so this server does not either.
        assert_eq!(names, ["GET /api/blog/posts/{id}", "GET /api/mail/{id}", "_OTHER"]);
        let [post, mail, _] = &spans[..] else { unreachable!() };
        assert_eq!(post.span_context.trace_id().to_string(), TRACE);
        assert_eq!(post.parent_span_id.to_string(), CALLER);
        assert_eq!(post.span_kind, SpanKind::Server);
        assert_eq!(attribute(post, "http.route").as_deref(), Some("/api/blog/posts/{id}"));
        assert_eq!(attribute(post, "http.response.status_code").as_deref(), Some("200"));
        assert_eq!(post.status, Status::Unset);
        assert_ne!(mail.span_context.trace_id().to_string(), TRACE);
        assert_eq!(attribute(mail, "error.type").as_deref(), Some("502"));
        assert_eq!(mail.status, Status::error(""));
        assert!(!format!("{spans:?}").contains("secret"));

        let logs = logs.get_emitted_logs().unwrap();
        let from_mail: Vec<_> = logs
            .iter()
            .filter(|log| {
                log.record
                    .trace_context()
                    .is_some_and(|context| context.trace_id == mail.span_context.trace_id())
            })
            .collect();
        assert!(from_mail.iter().any(|log| format!("{:?}", log.record.body()).contains("trouble")));
        assert!(!format!("{logs:?}").contains("not worth sending"));
    }
}
