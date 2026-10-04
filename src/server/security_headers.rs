//! Security headers added to every response. The embedded UI is a Vite build that loads one module script and
//! one stylesheet from `/assets`, uses no inline scripts or styles in its HTML, and talks only to its own origin
//! (HTTP API and console WebSocket), so a strict same-origin policy fits it.
use axum::extract::Request;
use axum::http::{header, HeaderMap, HeaderName, HeaderValue};
use axum::middleware::Next;
use axum::response::Response;

/// `connect-src 'self'` also covers same-origin `ws:`/`wss:` in current browsers (CSP Level 3).
/// `img-src data:` is needed for the inline SVG favicon in `index.html`.
pub(crate) const CONTENT_SECURITY_POLICY: &str =
    "default-src 'self'; script-src 'self'; style-src 'self'; \
    img-src 'self' data:; font-src 'self'; connect-src 'self'; object-src 'none'; base-uri 'none'; \
    form-action 'self'; frame-ancestors 'none'";

/// Adds the security headers (without overriding a header a handler already set) and marks API responses as
/// non-cacheable, since they carry tokens, tickets and private server data.
pub(crate) async fn security_headers(request: Request, next: Next) -> Response {
    let is_api = is_api_path(request.uri().path());
    let mut response = next.run(request).await;
    apply_security_headers(response.headers_mut(), is_api);
    response
}

fn apply_security_headers(headers: &mut HeaderMap, is_api: bool) {
    let mut insert_if_absent = |name: HeaderName, value: &'static str| {
        headers
            .entry(name)
            .or_insert(HeaderValue::from_static(value));
    };
    insert_if_absent(header::CONTENT_SECURITY_POLICY, CONTENT_SECURITY_POLICY);
    insert_if_absent(header::X_CONTENT_TYPE_OPTIONS, "nosniff");
    insert_if_absent(header::REFERRER_POLICY, "no-referrer");
    insert_if_absent(header::X_FRAME_OPTIONS, "DENY");
    if is_api {
        insert_if_absent(header::CACHE_CONTROL, "no-store");
    }
}

/// `/api` or anything below `/api/`.
pub(crate) fn is_api_path(path: &str) -> bool {
    path == "/api" || path.starts_with("/api/")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn value(headers: &HeaderMap, name: HeaderName) -> Option<&str> {
        headers.get(name).and_then(|v| v.to_str().ok())
    }

    #[test]
    fn non_api_responses_get_the_four_security_headers_and_no_cache_control() {
        let mut headers = HeaderMap::new();
        apply_security_headers(&mut headers, false);

        assert_eq!(headers.len(), 4);
        assert_eq!(
            value(&headers, header::CONTENT_SECURITY_POLICY),
            Some(CONTENT_SECURITY_POLICY)
        );
        assert_eq!(
            value(&headers, header::X_CONTENT_TYPE_OPTIONS),
            Some("nosniff")
        );
        assert_eq!(
            value(&headers, header::REFERRER_POLICY),
            Some("no-referrer")
        );
        assert_eq!(value(&headers, header::X_FRAME_OPTIONS), Some("DENY"));
        assert!(headers.get(header::CACHE_CONTROL).is_none());
    }

    #[test]
    fn api_responses_are_also_marked_no_store() {
        let mut headers = HeaderMap::new();
        apply_security_headers(&mut headers, true);

        assert_eq!(headers.len(), 5);
        assert_eq!(value(&headers, header::CACHE_CONTROL), Some("no-store"));
    }

    #[test]
    fn headers_set_by_a_handler_are_not_overridden() {
        let mut headers = HeaderMap::new();
        headers.insert(
            header::CACHE_CONTROL,
            HeaderValue::from_static("private, max-age=5"),
        );
        headers.insert(
            header::X_FRAME_OPTIONS,
            HeaderValue::from_static("SAMEORIGIN"),
        );
        apply_security_headers(&mut headers, true);

        assert_eq!(
            value(&headers, header::CACHE_CONTROL),
            Some("private, max-age=5")
        );
        assert_eq!(value(&headers, header::X_FRAME_OPTIONS), Some("SAMEORIGIN"));
        assert_eq!(headers.get_all(header::CACHE_CONTROL).iter().count(), 1);
    }

    #[test]
    fn api_paths_are_recognised_by_segment() {
        for path in ["/api", "/api/", "/api/servers"] {
            assert!(is_api_path(path), "{path}");
        }
        for path in ["/apiary", "/", "/servidores", "/assets/index.js"] {
            assert!(!is_api_path(path), "{path}");
        }
    }

    #[test]
    fn content_security_policy_is_strict() {
        for required in [
            "frame-ancestors 'none'",
            "object-src 'none'",
            "script-src 'self'",
        ] {
            assert!(CONTENT_SECURITY_POLICY.contains(required), "{required}");
        }
        for forbidden in ["unsafe-inline", "unsafe-eval"] {
            assert!(!CONTENT_SECURITY_POLICY.contains(forbidden), "{forbidden}");
        }
    }
}
