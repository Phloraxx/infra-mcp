//! Embedded dashboard only. The parent router applies the shared middleware.
use axum::{
    Router,
    http::header,
    response::{IntoResponse, Response},
    routing::get,
};

use super::AppState;

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route("/", get(dashboard_index))
        .route("/app.js", get(dashboard_js))
        .route("/styles.css", get(dashboard_css))
        .route("/vendor/xterm.js", get(dashboard_terminal_js))
        .route("/vendor/xterm.css", get(dashboard_terminal_css))
        .route("/assets/logo.png", get(dashboard_logo))
        .route("/assets/workspace.png", get(dashboard_workspace))
        .route("/favicon.png", get(dashboard_favicon))
        .route("/favicon.ico", get(dashboard_favicon_ico))
        .route("/apple-touch-icon.png", get(dashboard_touch_icon))
}

const DASHBOARD_HTML: &str = include_str!("../../../apps/dashboard/index.html");
const DASHBOARD_JS: &str = include_str!("../../../apps/dashboard/app.js");
const DASHBOARD_CSS: &str = include_str!("../../../apps/dashboard/styles.css");

async fn dashboard_index() -> Response {
    static_response(DASHBOARD_HTML, "text/html; charset=utf-8")
}
async fn dashboard_js() -> Response {
    static_response(DASHBOARD_JS, "text/javascript; charset=utf-8")
}
async fn dashboard_css() -> Response {
    static_response(DASHBOARD_CSS, "text/css; charset=utf-8")
}
async fn dashboard_logo() -> Response {
    image_response(
        include_bytes!("../../../apps/dashboard/assets/logo.png"),
        "image/png",
    )
}
async fn dashboard_workspace() -> Response {
    image_response(
        include_bytes!("../../../apps/dashboard/assets/workspace.png"),
        "image/png",
    )
}
async fn dashboard_favicon() -> Response {
    image_response(
        include_bytes!("../../../apps/dashboard/assets/favicon.png"),
        "image/png",
    )
}
async fn dashboard_favicon_ico() -> Response {
    image_response(
        include_bytes!("../../../apps/dashboard/assets/favicon.ico"),
        "image/x-icon",
    )
}
async fn dashboard_touch_icon() -> Response {
    image_response(
        include_bytes!("../../../apps/dashboard/assets/apple-touch-icon.png"),
        "image/png",
    )
}
fn image_response(data: &'static [u8], content_type: &'static str) -> Response {
    (
        [
            (header::CONTENT_TYPE, content_type),
            (header::CACHE_CONTROL, "no-store"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        data,
    )
        .into_response()
}

async fn dashboard_terminal_js() -> Response {
    static_response(
        include_str!("../../../apps/dashboard/vendor/xterm.js"),
        "text/javascript; charset=utf-8",
    )
}
async fn dashboard_terminal_css() -> Response {
    static_response(
        include_str!("../../../apps/dashboard/vendor/xterm.css"),
        "text/css; charset=utf-8",
    )
}

fn static_response(body: &'static str, content_type: &'static str) -> Response {
    (
        [
            (header::CONTENT_TYPE, content_type),
            (header::CACHE_CONTROL, "no-store"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            (
                header::CONTENT_SECURITY_POLICY,
                // xterm renders its grid using generated styles. Script execution
                // remains self-only; no remote assets or inline scripts are allowed.
                "default-src 'self'; connect-src 'self'; img-src 'self' data:; style-src 'self' 'unsafe-inline'; script-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'self'",
            ),
        ],
        body,
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn dashboard_asset_headers_are_preserved() {
        let page = dashboard_index().await;
        let html = "text/html; charset=utf-8";
        assert_eq!(page.headers()[header::CONTENT_TYPE], html);
        assert!(page.headers().contains_key(header::CONTENT_SECURITY_POLICY));
        let icon = dashboard_favicon().await;
        assert_eq!(icon.headers()[header::CONTENT_TYPE], "image/png");
        for response in [page, icon, dashboard_terminal_js().await] {
            assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
            assert_eq!(
                response.headers()[header::X_CONTENT_TYPE_OPTIONS],
                "nosniff"
            );
        }
    }
}
