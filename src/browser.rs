//! What a browser is told with every answer, and what is not taken from one.
//!
//! The page this server serves runs nobody's code but its own, is framed by
//! nobody, and asks nothing of any other machine. Said out loud, a browser
//! holds it to that: a flaw that let somebody's text become markup would find
//! no script allowed to run and nowhere to send what it read (ADR 0042).

use axum::{
    Json,
    extract::Request,
    http::{HeaderName, HeaderValue, Method, StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Response},
};
use serde_json::json;

/// Everything from here and nothing from elsewhere.
///
/// Styles written into the page are let through: the opening screen is painted
/// by some before the stylesheet arrives, and the components size and place
/// themselves with others. A style can spoil a page; it cannot read it.
const POLICY: &str = "default-src 'none'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; font-src 'self'; \
                      connect-src 'self'; form-action 'self'; base-uri 'none'; frame-ancestors 'none'";

/// Which page a request came from, as the browser itself puts it. Not a name a
/// script can set, and not sent by anything that is not a browser.
const SITE: HeaderName = HeaderName::from_static("sec-fetch-site");

/// Refuses a change asked for by somebody else's page, and says in every answer
/// what the page may do.
pub async fn guard(request: Request, next: Next) -> Response {
    let api = request.uri().path().starts_with("/api/");
    let mut response = if changes(request.method()) && from_another_page(request.headers().get(SITE)) {
        // `SameSite=Strict` keeps the cookie from another site, and a site is
        // a host whatever the port: the next application on the same machine
        // is not another one.
        (StatusCode::FORBIDDEN, Json(json!({ "error": "this request comes from another site's page" }))).into_response()
    } else {
        next.run(request).await
    };

    let headers = response.headers_mut();
    headers.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static(POLICY));
    headers.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    headers.insert(header::REFERRER_POLICY, HeaderValue::from_static("same-origin"));
    if api {
        // People's hours and pay, on a computer that may be shared: read from
        // the server each time, and not left on the disk.
        headers.entry(header::CACHE_CONTROL).or_insert(HeaderValue::from_static("no-store"));
    }
    response
}

fn changes(method: &Method) -> bool {
    !matches!(*method, Method::GET | Method::HEAD | Method::OPTIONS)
}

/// `none` is a person's own doing - an address typed, a bookmark - and the
/// absence of the header is not a browser, or one over plain HTTP, where none
/// of them sends it.
fn from_another_page(site: Option<&HeaderValue>) -> bool {
    site.is_some_and(|site| site == "cross-site" || site == "same-site")
}

#[cfg(test)]
mod tests {
    use axum::{Router, body::Body, middleware, routing::post};
    use tower::ServiceExt;

    use super::*;

    async fn answer(method: Method, path: &str, site: Option<&str>) -> Response {
        let router = Router::new()
            .route("/api/v1/thing", post(|| async { "done" }).get(|| async { "read" }))
            .route("/kept", axum::routing::get(|| async { ([(header::CACHE_CONTROL, "max-age=60")], "file") }))
            .layer(middleware::from_fn(guard));
        let mut request = Request::builder().method(method).uri(path);
        if let Some(site) = site {
            request = request.header(SITE, site);
        }
        router.oneshot(request.body(Body::empty()).unwrap()).await.unwrap()
    }

    #[tokio::test]
    async fn a_change_is_not_taken_from_another_page() {
        for site in ["cross-site", "same-site"] {
            assert_eq!(
                answer(Method::POST, "/api/v1/thing", Some(site)).await.status(),
                StatusCode::FORBIDDEN,
                "{site}"
            );
            assert_eq!(
                answer(Method::GET, "/api/v1/thing", Some(site)).await.status(),
                StatusCode::OK,
                "a link in a chat is one"
            );
        }
        for site in [Some("same-origin"), Some("none"), None] {
            assert_eq!(answer(Method::POST, "/api/v1/thing", site).await.status(), StatusCode::OK, "{site:?}");
        }
    }

    #[tokio::test]
    async fn every_answer_says_what_the_page_may_do() {
        for (method, path, site) in [
            (Method::GET, "/api/v1/thing", None),
            (Method::GET, "/nothing", None),
            (Method::POST, "/api/v1/thing", Some("cross-site")),
        ] {
            let response = answer(method, path, site).await;
            let policy = response.headers()[header::CONTENT_SECURITY_POLICY].to_str().unwrap();
            assert!(
                policy.contains("script-src 'self';") && policy.contains("frame-ancestors 'none'"),
                "{path}: {policy}"
            );
            assert_eq!(response.headers()[header::X_CONTENT_TYPE_OPTIONS], "nosniff", "{path}");
            assert_eq!(response.headers()[header::REFERRER_POLICY], "same-origin", "{path}");
        }
    }

    #[tokio::test]
    async fn what_the_api_answers_is_not_left_on_the_disk() {
        assert_eq!(answer(Method::GET, "/api/v1/thing", None).await.headers()[header::CACHE_CONTROL], "no-store");
        assert_eq!(
            answer(Method::GET, "/kept", None).await.headers()[header::CACHE_CONTROL],
            "max-age=60",
            "a file's own word stands"
        );
    }
}
