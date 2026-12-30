//! Traversal: unsafe segments are 400, anything resolving outside the root is 404, and the file
//! beside the root is never returned.

use axum::http::StatusCode;

use crate::fakes::{SECRET, TempUi, bare, get};

#[tokio::test]
async fn ui_traversal_never_returns_the_secret() {
    let ui = TempUi::new();
    let app = ui.app(bare());
    for path in [
        "/../secret.txt",
        "/%2e%2e/secret.txt",
        "/%2E%2E/secret.txt",
        "/assets/%2e%2e%2f..%2fsecret.txt",
        "/assets/..%5csecret.txt",
        "/assets/%00x",
        "/assets/./app.js",
        "/c:/secret.txt",
        "/assets/%zz",
        "/assets/%ff",
    ] {
        let res = get(&app, path).await;
        assert!(
            res.status == StatusCode::BAD_REQUEST || res.status == StatusCode::NOT_FOUND,
            "{path}: {}",
            res.status
        );
        assert_eq!(
            res.header("x-content-type-options"),
            Some("nosniff"),
            "{path}"
        );
        assert!(!res.text().contains(SECRET), "{path}");
    }
}

#[tokio::test]
async fn ui_unsafe_segments_are_400() {
    let ui = TempUi::new();
    let app = ui.app(bare());
    for path in [
        "/../secret.txt",
        "/%2e%2e/secret.txt",
        "/assets/%2e%2e%2f..%2fsecret.txt",
        "/assets/..%5csecret.txt",
        "/assets/%00x",
        "/a%3ab",
    ] {
        assert_eq!(
            get(&app, path).await.status,
            StatusCode::BAD_REQUEST,
            "{path}"
        );
    }
}

#[cfg(unix)]
#[tokio::test]
async fn ui_symlink_outside_root_is_404() {
    let ui = TempUi::new();
    let assets = ui.root().join("assets");
    std::os::unix::fs::symlink(ui.base().join("secret.txt"), assets.join("leak.js")).unwrap();
    std::os::unix::fs::symlink(ui.base(), ui.root().join("up")).unwrap();
    let app = ui.app(bare());
    for path in ["/assets/leak.js", "/up/secret.txt"] {
        let res = get(&app, path).await;
        assert_eq!(res.status, StatusCode::NOT_FOUND, "{path}");
        assert!(!res.text().contains(SECRET), "{path}");
    }
}
