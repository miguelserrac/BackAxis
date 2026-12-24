//! Cross-origin access and compression, applied to every answer.

use std::io::Write;

use axum::body::Body;
use axum::extract::Request;
use axum::http::{header, HeaderMap, HeaderName, HeaderValue, Method, StatusCode};
use axum::middleware::Next;
use axum::response::Response;
use flate2::{write::GzEncoder, Compression};

/// Smaller answers are not worth compressing.
const MIN_GZIP: usize = 2048;
const METHODS: &str = "DELETE, GET, HEAD, OPTIONS, PATCH, POST, PUT, QUERY";

/// The windows of the application, and the development server on this computer.
fn allowed_origin(origin: &str) -> bool {
    if origin == "tauri://localhost" {
        return true;
    }
    let Some(host) = origin.strip_prefix("http://").or_else(|| origin.strip_prefix("https://")) else {
        return false;
    };
    let (name, port) = host.split_once(':').map_or((host, None), |(n, p)| (n, Some(p)));
    match name {
        "tauri.localhost" => port.is_none(),
        "localhost" | "127.0.0.1" => port.is_none_or(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit())),
        _ => false,
    }
}

fn text<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers.get(name).and_then(|v| v.to_str().ok())
}

fn vary(headers: &mut HeaderMap, name: &str) {
    let value = text(headers, "vary").map_or_else(|| name.to_string(), |v| format!("{v}, {name}"));
    if let Ok(value) = HeaderValue::from_str(&value) {
        headers.insert(header::VARY, value);
    }
}

fn preflight(request: &HeaderMap, origin: &str) -> Response {
    let allowed = allowed_origin(origin);
    let (status, body) =
        if allowed { (StatusCode::OK, "OK") } else { (StatusCode::BAD_REQUEST, "Disallowed CORS origin") };
    let mut response = Response::new(Body::from(body));
    *response.status_mut() = status;
    let headers = response.headers_mut();
    let mut set = |name: HeaderName, value: &str| HeaderValue::from_str(value).map(|v| headers.insert(name, v)).ok();
    set(header::CONTENT_TYPE, "text/plain; charset=utf-8");
    set(
        header::VARY,
        "Origin, Access-Control-Request-Method, Access-Control-Request-Headers, \
         Access-Control-Request-Private-Network",
    );
    set(header::ACCESS_CONTROL_ALLOW_METHODS, METHODS);
    set(header::ACCESS_CONTROL_MAX_AGE, "600");
    if let Some(requested) = text(request, "access-control-request-headers") {
        set(header::ACCESS_CONTROL_ALLOW_HEADERS, requested);
    }
    if allowed {
        set(header::ACCESS_CONTROL_ALLOW_ORIGIN, origin);
    }
    response
}

/// Media types that are compressed already, or that must arrive piece by piece.
fn incompressible(headers: &HeaderMap) -> bool {
    text(headers, "content-type").is_some_and(|t| t.starts_with("text/event-stream") || t == "application/zip")
}

async fn compress(response: Response, accepted: bool) -> Response {
    let (mut parts, body) = response.into_parts();
    let Ok(body) = axum::body::to_bytes(body, usize::MAX).await else {
        return Response::from_parts(parts, Body::empty());
    };
    if body.len() < MIN_GZIP {
        return Response::from_parts(parts, body.into());
    }
    vary(&mut parts.headers, "Accept-Encoding");
    if !accepted {
        return Response::from_parts(parts, body.into());
    }
    let plain = body.clone();
    let pack = move || {
        let mut gzip = GzEncoder::new(Vec::with_capacity(plain.len() / 4), Compression::default());
        gzip.write_all(&plain).and_then(|()| gzip.finish())
    };
    match tokio::task::spawn_blocking(pack).await {
        Ok(Ok(packed)) => {
            parts.headers.insert(header::CONTENT_ENCODING, HeaderValue::from_static("gzip"));
            parts.headers.remove(header::CONTENT_LENGTH);
            Response::from_parts(parts, packed.into())
        }
        _ => Response::from_parts(parts, body.into()),
    }
}

pub async fn finish(request: Request, next: Next) -> Response {
    let headers = request.headers();
    let origin = text(headers, "origin").map(str::to_string);
    let gzip = text(headers, "accept-encoding").is_some_and(|v| v.contains("gzip"));
    if let Some(origin) = &origin {
        if request.method() == Method::OPTIONS && headers.contains_key("access-control-request-method") {
            return preflight(headers, origin);
        }
    }
    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    if let Some(origin) = origin.filter(|o| allowed_origin(o)).and_then(|o| HeaderValue::from_str(&o).ok()) {
        headers.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, origin);
    }
    vary(headers, "Origin");
    if incompressible(headers) {
        return response;
    }
    compress(response, gzip).await
}
