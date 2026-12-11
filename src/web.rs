//! Serving the web UI.
//!
//! The built SPA is compiled into the binary (ADR 0012): a self-hosted install
//! is one file, and the UI can never be from a different build than the API it
//! calls. In development the app is served by Vite, which proxies `/api` here,
//! so this path is what a release does rather than what a developer waits for.
//!
//! The fallback is the whole routing story. A single-page app owns its own
//! paths, so anything the API has not claimed is answered with `index.html`
//! and the browser decides what to draw. Without that, a refresh on `/privacy`
//! would 404 - the server has no such file, and only the app knows the route.
//!
//! A text file is stored three times: as it is, and compressed with brotli and
//! gzip when the UI was built (`frontend/tools/precompress.ts`). Compressing
//! once at the highest setting beats doing it on every request at a low one,
//! and the server needs no compressor of its own. Browsers offer brotli only
//! over HTTPS, so gzip is what a server on a home network answers with.

use axum::{
    http::{HeaderMap, StatusCode, Uri, header},
    response::{IntoResponse, Response},
};
use rust_embed::{Embed, EmbeddedFile};

/// The contents of `frontend/dist`, as of compile time.
///
/// `allow_missing` because the directory is a build output: it is gitignored,
/// and `pnpm build` empties it before writing, so nothing committed can keep
/// it in place. Without this a clean checkout would not compile at all, and a
/// Rust-only contributor would be stopped by a missing Node toolchain.
///
/// A binary built that way is honest about it - every path answers "no web UI
/// was built into this binary" rather than an empty page.
#[derive(Embed)]
#[folder = "frontend/dist"]
#[allow_missing = true]
struct Assets;

/// The encodings a file may be stored in beside its plain self, the one that
/// comes out smaller first: the name in the headers, and the suffix in `dist`.
const ENCODINGS: [(&str, &str); 2] = [("br", ".br"), ("gzip", ".gz")];

/// Whether a browser takes an encoding, by its `Accept-Encoding`.
///
/// `q=0` is a refusal (RFC 9110), and the one reason this is not a search for
/// the name in the header.
fn accepts(offered: &str, encoding: &str) -> bool {
    let weight = |name: &str| {
        offered.split(',').find_map(|offer| {
            let mut parts = offer.split(';').map(str::trim);
            if !parts.next()?.eq_ignore_ascii_case(name) {
                return None;
            }
            let q = parts.find_map(|part| part.strip_prefix("q=").or_else(|| part.strip_prefix("Q=")));
            Some(q.map_or(1.0, |q| q.parse::<f32>().unwrap_or(0.0)))
        })
    };
    weight(encoding).or_else(|| weight("*")).is_some_and(|q| q > 0.0)
}

/// The stored copy of a file the browser takes, and the encoding it is in.
fn encoded(path: &str, headers: &HeaderMap) -> Option<(&'static str, EmbeddedFile)> {
    let offered = headers.get(header::ACCEPT_ENCODING)?.to_str().ok()?;
    ENCODINGS
        .iter()
        .filter(|(encoding, _)| accepts(offered, encoding))
        .find_map(|(encoding, suffix)| Assets::get(&format!("{path}{suffix}")).map(|file| (*encoding, file)))
}

/// A file as the browser takes it: a compressed copy where there is one and it
/// is accepted, the plain file otherwise. `mime` and `cache` are the plain
/// file's either way - the copy is the same file, travelling lighter.
fn file_response(path: &str, plain: EmbeddedFile, mime: String, cache: &'static str, headers: &HeaderMap) -> Response {
    let (encoding, file) = match encoded(path, headers) {
        Some((encoding, file)) => (Some(encoding), file),
        None => (None, plain),
    };
    let mut response = (
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, mime),
            (header::CACHE_CONTROL, cache.to_string()),
            // Said on the plain answer too: a cache that kept it must ask
            // again for a browser that takes less.
            (header::VARY, "Accept-Encoding".to_string()),
        ],
        file.data,
    )
        .into_response();
    if let Some(encoding) = encoding {
        response
            .headers_mut()
            .insert(header::CONTENT_ENCODING, header::HeaderValue::from_static(encoding));
    }
    response
}

/// The embedded file at a path, if the path names one.
///
/// A compressed copy is not a file of its own: asked for by its name it would
/// answer bytes under a type that says nothing about them.
fn asset(path: &str) -> Option<EmbeddedFile> {
    if ENCODINGS.iter().any(|(_, suffix)| path.ends_with(suffix)) {
        return None;
    }
    Assets::get(path)
}

/// Answers a request that no API route matched.
///
/// An asset if there is one at that path, `index.html` otherwise.
pub async fn serve(uri: Uri, headers: HeaderMap) -> Response {
    let path = uri.path().trim_start_matches('/');

    // An empty path is the app's root, which is the document itself.
    if path.is_empty() {
        return index_html(&headers);
    }

    match asset(path) {
        Some(file) => {
            // The type is decided at compile time for this exact file, by the
            // same crate that embedded it - not guessed again here from a path
            // that could disagree with what was stored.
            let mime = file.metadata.mimetype().to_string();
            // Vite fingerprints asset filenames, so a name that exists never
            // changes content and can be cached hard. The document itself is
            // not in this branch.
            file_response(path, file, mime, cache_control(path), &headers)
        }
        // Not an asset: a client-side route, and the app resolves it.
        None => index_html(&headers),
    }
}

/// The application document.
///
/// Answered for every unmatched path, including ones the app will itself treat
/// as unknown - the server cannot tell a mistyped URL from a valid route it
/// has never heard of, and only the app can.
fn index_html(headers: &HeaderMap) -> Response {
    match Assets::get("index.html") {
        // Never cached: it names the fingerprinted bundles, so a stale copy
        // would keep pointing at a build that no longer exists.
        Some(file) => file_response("index.html", file, "text/html; charset=utf-8".to_string(), "no-cache", headers),
        // A binary built without a frontend. Says so plainly rather than
        // answering an empty 200, which reads as "the app is broken".
        None => (
            StatusCode::NOT_FOUND,
            [(header::CONTENT_TYPE, "text/plain; charset=utf-8")],
            "no web UI was built into this binary; the API is at /api/v1",
        )
            .into_response(),
    }
}

/// How long a browser may keep a file.
///
/// Fingerprinted names (`index-X9yN6mCH.js`) are immutable by construction;
/// anything else keeps a short leash because its name says nothing about its
/// contents.
fn cache_control(path: &str) -> &'static str {
    if path.starts_with("assets/") {
        "public, max-age=31536000, immutable"
    } else {
        "public, max-age=3600"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fingerprinted_bundles_are_cached_forever_and_others_are_not() {
        // The failure this guards is invisible and lasts a year: caching
        // `index.html` immutably would pin a browser to a build that has been
        // replaced, with no way to recover but a hard reload.
        assert_eq!(cache_control("assets/index-X9yN6mCH.js"), "public, max-age=31536000, immutable");
        assert_eq!(cache_control("favicon.svg"), "public, max-age=3600");
        assert_eq!(cache_control("index.html"), "public, max-age=3600");
    }

    /// Whether this binary carries a built frontend at all.
    ///
    /// The suite runs both ways - a developer who has never run `pnpm build`
    /// and CI, which builds it first - so the assertions below say which case
    /// they are in rather than accepting either outcome for the same input.
    fn frontend_was_embedded() -> bool {
        Assets::get("index.html").is_some()
    }

    #[tokio::test]
    async fn a_client_side_route_is_answered_with_the_document() {
        // A refresh on `/privacy` must not 404: the server has no such file,
        // and only the app knows the route.
        let response = serve("/privacy".parse().unwrap(), HeaderMap::new()).await;
        let content_type = response
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default()
            .to_string();

        if frontend_was_embedded() {
            assert_eq!(response.status(), StatusCode::OK, "a built app must answer its own routes");
            assert_eq!(content_type, "text/html; charset=utf-8");
        } else {
            // Without a frontend there is nothing to answer with, and saying
            // so beats an empty 200 that reads as a broken app.
            assert_eq!(response.status(), StatusCode::NOT_FOUND);
            assert_eq!(content_type, "text/plain; charset=utf-8");
        }
    }

    #[tokio::test]
    async fn the_root_is_the_document_too() {
        let response = serve("/".parse().unwrap(), HeaderMap::new()).await;
        let expected = if frontend_was_embedded() { StatusCode::OK } else { StatusCode::NOT_FOUND };
        assert_eq!(response.status(), expected);
    }

    #[tokio::test]
    async fn an_embedded_asset_is_served_with_its_own_type() {
        // Skipped rather than faked when there is no build: asserting on an
        // asset that does not exist would test the fallback a second time.
        let Some(name) = Assets::iter().find(|name| name.ends_with(".js")) else {
            eprintln!("skipped: no frontend build is embedded in this binary");
            return;
        };

        let response = serve(format!("/{name}").parse().unwrap(), HeaderMap::new()).await;
        assert_eq!(response.status(), StatusCode::OK);

        let content_type = response.headers().get(header::CONTENT_TYPE).unwrap().to_str().unwrap();
        assert!(content_type.contains("javascript"), "a bundle served as `{content_type}` will not execute");

        let cache = response.headers().get(header::CACHE_CONTROL).unwrap().to_str().unwrap();
        assert!(cache.contains("immutable"), "a fingerprinted bundle should be cached hard, got `{cache}`");
    }

    #[test]
    fn an_encoding_is_taken_when_offered_and_not_refused() {
        assert!(accepts("gzip, deflate, br, zstd", "br"));
        assert!(accepts("gzip, deflate", "gzip"));
        assert!(!accepts("gzip, deflate", "br"), "what a browser offers over plain HTTP");
        assert!(accepts("GZIP;q=0.5", "gzip"), "names are read whatever their case");
        assert!(!accepts("br;q=0, gzip", "br"), "zero is a refusal");
        assert!(accepts("*", "gzip") && !accepts("*;q=0", "gzip"));
        assert!(!accepts("gzip;q=0, *", "gzip"), "named beats the star");
        assert!(!accepts("", "gzip") && !accepts("identity", "gzip"));
        assert!(!accepts("xgzip", "gzip"), "a name, not a part of one");
    }

    #[tokio::test]
    async fn a_bundle_travels_compressed_to_a_browser_that_takes_it() {
        let Some(name) = Assets::iter().find(|name| name.ends_with(".js") && Assets::get(&format!("{name}.gz")).is_some()) else {
            eprintln!("skipped: no compressed frontend build is embedded in this binary");
            return;
        };
        let get = async |offered: Option<&'static str>, path: String| {
            let mut headers = HeaderMap::new();
            if let Some(offered) = offered {
                headers.insert(header::ACCEPT_ENCODING, header::HeaderValue::from_static(offered));
            }
            let response = serve(path.parse().unwrap(), headers).await;
            let text = |name: header::HeaderName| response.headers().get(name).map(|value| value.to_str().unwrap().to_string());
            let described = (text(header::CONTENT_ENCODING), text(header::CONTENT_TYPE), text(header::VARY));
            let body = axum::body::to_bytes(response.into_body(), usize::MAX).await.unwrap();
            (described, body.len())
        };

        let ((encoding, mime, vary), plain) = get(None, format!("/{name}")).await;
        assert_eq!((encoding, vary.as_deref()), (None, Some("Accept-Encoding")));
        let ((encoding, zipped_mime, _), gzipped) = get(Some("gzip, deflate"), format!("/{name}")).await;
        assert_eq!(encoding.as_deref(), Some("gzip"));
        assert_eq!(zipped_mime, mime, "still a script, whatever it travels as");
        assert!(gzipped < plain, "{gzipped} against {plain}");
        let ((encoding, _, _), brotli) = get(Some("gzip, deflate, br, zstd"), format!("/{name}")).await;
        assert_eq!(encoding.as_deref(), Some("br"));
        assert!(brotli < gzipped, "{brotli} against {gzipped}");

        // The document too, and a copy asked for by its own name is a path
        // the app has never heard of rather than a file.
        let ((encoding, _, _), _) = get(Some("gzip"), "/".to_string()).await;
        assert_eq!(encoding.as_deref(), Some("gzip"));
        let ((_, mime, _), _) = get(None, format!("/{name}.gz")).await;
        assert_eq!(mime.as_deref(), Some("text/html; charset=utf-8"));
    }
}
