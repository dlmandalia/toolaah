//! `/`, client routes, assets, HEAD, other methods, and a missing static directory.

use axum::http::{Method, StatusCode};

use crate::fakes::{APP_CSS, APP_JS, INDEX, TempUi, bare, call, get};

#[tokio::test]
async fn ui_root_serves_index_html() {
    let ui = TempUi::new();
    let app = ui.app(bare());
    let res = get(&app, "/").await;
    assert_eq!(res.status, StatusCode::OK);
    assert_eq!(res.header("content-type"), Some("text/html; charset=utf-8"));
    assert_eq!(res.header("x-content-type-options"), Some("nosniff"));
    assert_eq!(res.text(), INDEX);
}

#[tokio::test]
async fn ui_client_route_serves_index_html() {
    let ui = TempUi::new();
    let app = ui.app(bare());
    for path in ["/bookings/42", "/bookings/42?tab=history", "/settings"] {
        let res = get(&app, path).await;
        assert_eq!(res.status, StatusCode::OK, "{path}");
        assert_eq!(
            res.header("content-type"),
            Some("text/html; charset=utf-8"),
            "{path}"
        );
        assert_eq!(res.text(), INDEX, "{path}");
    }
}

#[tokio::test]
async fn ui_assets_carry_content_type_and_nosniff() {
    let ui = TempUi::new();
    let app = ui.app(bare());
    for (path, ctype, body) in [
        ("/assets/app.js", "text/javascript; charset=utf-8", APP_JS),
        ("/assets/app.css", "text/css; charset=utf-8", APP_CSS),
        ("/index.html", "text/html; charset=utf-8", INDEX),
    ] {
        let res = get(&app, path).await;
        assert_eq!(res.status, StatusCode::OK, "{path}");
        assert_eq!(res.header("content-type"), Some(ctype), "{path}");
        assert_eq!(
            res.header("x-content-type-options"),
            Some("nosniff"),
            "{path}"
        );
        assert_eq!(res.text(), body, "{path}");
    }
}

#[tokio::test]
async fn ui_missing_asset_is_404_not_index() {
    let ui = TempUi::new();
    let app = ui.app(bare());
    for path in ["/assets/missing.js", "/assets", "/assets/"] {
        let res = get(&app, path).await;
        assert_eq!(res.status, StatusCode::NOT_FOUND, "{path}");
        assert_eq!(
            res.header("x-content-type-options"),
            Some("nosniff"),
            "{path}"
        );
        assert!(!res.text().contains("synthetic ui"), "{path}");
    }
}

#[tokio::test]
async fn ui_head_matches_get_without_body() {
    let ui = TempUi::new();
    let app = ui.app(bare());
    for path in ["/", "/assets/app.js", "/assets/missing.js"] {
        let got = get(&app, path).await;
        let head = call(&app, Method::HEAD, path).await;
        assert_eq!(head.status, got.status, "{path}");
        assert_eq!(head.headers, got.headers, "{path}");
        assert!(head.body.is_empty(), "{path}");
    }
    let head = call(&app, Method::HEAD, "/").await;
    assert_eq!(head.status, StatusCode::OK);
    assert_eq!(
        head.header("content-length"),
        Some(INDEX.len().to_string().as_str())
    );
}

#[tokio::test]
async fn ui_other_methods_are_405_with_allow() {
    let ui = TempUi::new();
    let app = ui.app(bare());
    for method in [Method::POST, Method::PUT, Method::DELETE, Method::PATCH] {
        let res = call(&app, method.clone(), "/").await;
        assert_eq!(res.status, StatusCode::METHOD_NOT_ALLOWED, "{method}");
        assert_eq!(res.header("allow"), Some("GET, HEAD"), "{method}");
        assert_eq!(
            res.header("x-content-type-options"),
            Some("nosniff"),
            "{method}"
        );
        assert!(res.body.is_empty(), "{method}");
    }
}

#[tokio::test]
async fn ui_missing_index_is_404() {
    let ui = TempUi::new();
    std::fs::remove_file(ui.root().join("index.html")).unwrap();
    let app = ui.app(bare());
    for path in ["/", "/bookings/42"] {
        let res = get(&app, path).await;
        assert_eq!(res.status, StatusCode::NOT_FOUND, "{path}");
        assert_eq!(
            res.header("x-content-type-options"),
            Some("nosniff"),
            "{path}"
        );
    }
    assert_eq!(get(&app, "/assets/app.js").await.status, StatusCode::OK);
}

#[tokio::test]
async fn ui_missing_dir_keeps_404_and_health() {
    let ui = TempUi::new();
    let app = toolaah_api::router::router_with_ui(bare(), &ui.root().join("nope"));
    let res = get(&app, "/").await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);
    assert_eq!(res.header("x-content-type-options"), None);
    assert_eq!(get(&app, "/v1/healthz").await.status, StatusCode::OK);
    assert_eq!(get(&app, "/healthz").await.status, StatusCode::OK);
}

#[tokio::test]
async fn ui_file_as_dir_keeps_404() {
    let ui = TempUi::new();
    let app = toolaah_api::router::router_with_ui(bare(), &ui.root().join("index.html"));
    assert_eq!(get(&app, "/").await.status, StatusCode::NOT_FOUND);
    assert_eq!(get(&app, "/v1/healthz").await.status, StatusCode::OK);
}
