//! The web front end (`frontend/`, built with `bun run build`), served for
//! every path outside `/api`.
//!
//! Release builds embed `frontend/build`; debug builds read it from disk, so
//! a rebuilt front end shows without rebuilding the app. Client routes fall
//! back to `index.html`. Without a build, a page says how to make one.

use axum::{
    body::Body,
    http::{Method, StatusCode, Uri, header},
    response::Response,
};
use rust_embed::RustEmbed;

#[derive(RustEmbed)]
#[folder = "frontend/build"]
#[allow_missing = true]
struct Assets;

const INDEX: &str = "index.html";

const NOT_BUILT: &str = "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\">\
<title>Odezva</title></head><body style=\"font-family: sans-serif; margin: 3rem\">\
<h1>The Odezva front end is not built</h1>\
<p>Run <code>bun install &amp;&amp; bun run build</code> in <code>odezva-app/frontend</code>, \
then reload. The API is at <a href=\"/api/docs\">/api/docs</a>.</p></body></html>";

pub async fn serve(method: Method, uri: Uri) -> Response {
    if method != Method::GET && method != Method::HEAD {
        return response(StatusCode::METHOD_NOT_ALLOWED, Body::empty(), None, None);
    }
    let path = uri.path();
    if path == "/api" || path.starts_with("/api/") {
        return response(StatusCode::NOT_FOUND, Body::empty(), None, None);
    }

    let requested = path.trim_start_matches('/');
    let requested = if requested.is_empty() {
        INDEX
    } else {
        requested
    };
    let Some((asset, served)) = Assets::get(requested)
        .map(|asset| (asset, requested))
        .or_else(|| Assets::get(INDEX).map(|asset| (asset, INDEX)))
    else {
        return response(
            StatusCode::SERVICE_UNAVAILABLE,
            Body::from(NOT_BUILT),
            Some("text/html; charset=utf-8"),
            Some("no-cache"),
        );
    };

    let content_type = mime_guess::from_path(served)
        .first_or_octet_stream()
        .as_ref()
        .to_owned();
    // SvelteKit fingerprints everything under _app/immutable.
    let cache_control = if served.starts_with("_app/immutable/") {
        "public, max-age=31536000, immutable"
    } else {
        "no-cache"
    };
    let body = if method == Method::HEAD {
        Body::empty()
    } else {
        Body::from(asset.data)
    };
    response(
        StatusCode::OK,
        body,
        Some(&content_type),
        Some(cache_control),
    )
}

fn response(
    status: StatusCode,
    body: Body,
    content_type: Option<&str>,
    cache_control: Option<&str>,
) -> Response {
    let mut response = Response::builder().status(status);
    if let Some(content_type) = content_type {
        response = response.header(header::CONTENT_TYPE, content_type);
    }
    if let Some(cache_control) = cache_control {
        response = response.header(header::CACHE_CONTROL, cache_control);
    }
    response.body(body).expect("a valid front-end response")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn unknown_api_routes_are_not_the_front_end() {
        let response = serve(Method::GET, "/api/unknown".parse().unwrap()).await;
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn client_routes_get_the_app_shell_or_the_build_hint() {
        for path in ["/", "/projects/abc/materials"] {
            let response = serve(Method::GET, path.parse().unwrap()).await;
            let content_type = response.headers()[header::CONTENT_TYPE].to_str().unwrap();
            assert!(
                content_type.starts_with("text/html"),
                "{path}: {content_type}"
            );
            assert!(
                [StatusCode::OK, StatusCode::SERVICE_UNAVAILABLE].contains(&response.status()),
                "{path}"
            );
        }
    }

    #[tokio::test]
    async fn only_reads_are_served() {
        let response = serve(Method::POST, "/".parse().unwrap()).await;
        assert_eq!(response.status(), StatusCode::METHOD_NOT_ALLOWED);
    }
}
