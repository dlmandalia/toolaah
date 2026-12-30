//! CR-118 (D-601): `app::load_config` runs start-up steps 1 and 2 (`config::load`, then
//! `secrets::load`) and maps `SiteConfig` to `StartConfig`; no password reaches `Debug` or a
//! connect error. No Postgres is needed.
//! CR-156 (D-636): `[ai_adapter] url` maps to `StartConfig.ai_adapter_url`, and `app::start` hands
//! it to the builder before `wire_all`, so `ports.ai_adapter` is set on boot.

mod common;

use std::fs;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use toolaah_clock::SystemClock;
use toolaah_core_bin::app::{self, Connector, PgConnector, StartConfig};
use toolaah_core_bin::config;
use toolaah_core_bin::secrets;
use toolaah_core_bin::state::StartError;

const URL: &str = "postgresql://toolaah_app@db.example:5432/toolaah";

/// A per-test directory under the temp dir, removed on drop.
struct Fixture(PathBuf);

impl Fixture {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("toolaah-cr118-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Fixture(dir)
    }

    fn write(&self, name: &str, text: &str) -> PathBuf {
        let path = self.0.join(name);
        fs::write(&path, text).unwrap();
        path
    }

    /// Writes `site.toml` with `top` before `[db]`; the secret paths are TOML literal strings.
    fn site(&self, top: &str, url: &str, sync_mode: &str, pw: &Path, mon: &Path) -> PathBuf {
        let text = format!(
            "role = \"primary\"\nsite = \"pc\"\n{top}\n[db]\nurl = \"{url}\"\npassword_file = '{}'\nmon_password_file = '{}'\nsync_mode = \"{sync_mode}\"\n",
            pw.display(),
            mon.display(),
        );
        self.write("site.toml", &text)
    }

    /// `site.toml` with `[http] port = 8080` and the two default secret files.
    fn valid(&self, url: &str, sync_mode: &str) -> PathBuf {
        let pw = self.write("pw", "app-pw\n");
        let mon = self.write("mon", "mon-pw");
        self.site("[http]\nport = 8080\n", url, sync_mode, &pw, &mon)
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn load_err(path: &Path) -> StartError {
    match app::load_config(path) {
        Ok(cfg) => panic!("expected an error for {}, got {cfg:?}", path.display()),
        Err(e) => e,
    }
}

#[test]
fn valid_config_loads() {
    let fx = Fixture::new("valid");
    let cfg = app::load_config(&fx.valid(URL, "vps")).unwrap();
    assert_eq!(cfg.listen, "0.0.0.0:8080".parse::<SocketAddr>().unwrap());
    assert_eq!(cfg.standbys_needed, 1);
    assert_eq!(
        cfg.db_url,
        "postgresql://toolaah_app:app-pw@db.example:5432/toolaah"
    );
    assert_eq!(
        cfg.mon_url,
        "postgresql://toolaah_mon:mon-pw@db.example:5432/toolaah"
    );
}

#[test]
fn async_needs_no_standby() {
    let fx = Fixture::new("async");
    let cfg = app::load_config(&fx.valid(URL, "async")).unwrap();
    assert_eq!(cfg.standbys_needed, 0);
}

/// CR-205: `single_node` is the PC-only opt-in with no standby; `vps` still needs 1.
#[test]
fn single_node_needs_no_standby() {
    let fx = Fixture::new("single_node");
    let cfg = app::load_config(&fx.valid(URL, "single_node")).unwrap();
    assert_eq!(cfg.standbys_needed, 0);
    assert_eq!(cfg.sync_mode, config::SyncMode::SingleNode);
    assert_eq!(cfg.sync_standbys, vec!["vps".to_owned()], "loader default");
    let fx = Fixture::new("single_node_vps");
    let cfg = app::load_config(&fx.valid(URL, "vps")).unwrap();
    assert_eq!(cfg.standbys_needed, 1);
    assert_eq!(cfg.sync_mode, config::SyncMode::Vps);
    assert_eq!(cfg.sync_standbys, vec!["vps".to_owned()]);
}

#[test]
fn query_is_kept_in_both_urls() {
    let fx = Fixture::new("query");
    let url = "postgresql://toolaah_app@db.example:5432/toolaah?sslmode=require";
    let cfg = app::load_config(&fx.valid(url, "vps")).unwrap();
    assert_eq!(
        cfg.db_url,
        "postgresql://toolaah_app:app-pw@db.example:5432/toolaah?sslmode=require"
    );
    assert_eq!(
        cfg.mon_url,
        "postgresql://toolaah_mon:mon-pw@db.example:5432/toolaah?sslmode=require"
    );
}

#[test]
fn password_is_percent_encoded() {
    let fx = Fixture::new("encode");
    let pw = fx.write("pw", "p@ss:w/rd%\n");
    let mon = fx.write("mon", "a b~._-Z9");
    let path = fx.site("[http]\nport = 8080\n", URL, "vps", &pw, &mon);
    let cfg = app::load_config(&path).unwrap();
    assert!(
        cfg.db_url
            .starts_with("postgresql://toolaah_app:p%40ss%3Aw%2Frd%25@"),
        "{}",
        cfg.db_url
    );
    assert_eq!(
        cfg.mon_url,
        "postgresql://toolaah_mon:a%20b~._-Z9@db.example:5432/toolaah"
    );
}

#[test]
fn url_without_user_gets_toolaah_app() {
    let fx = Fixture::new("nouser");
    let cfg = app::load_config(&fx.valid("postgresql://db.example:5432/toolaah", "vps")).unwrap();
    assert!(
        cfg.db_url.starts_with("postgresql://toolaah_app:"),
        "{}",
        cfg.db_url
    );
    assert_eq!(
        cfg.db_url,
        "postgresql://toolaah_app:app-pw@db.example:5432/toolaah"
    );
    assert_eq!(
        cfg.mon_url,
        "postgresql://toolaah_mon:mon-pw@db.example:5432/toolaah"
    );
}

#[test]
fn bad_config_keeps_loader_text_and_exit_2() {
    let fx = Fixture::new("unknown");
    let pw = fx.write("pw", "app-pw");
    let mon = fx.write("mon", "mon-pw");
    let path = fx.site("env = \"x\"\n[http]\nport = 8080\n", URL, "vps", &pw, &mon);
    let e = load_err(&path);
    assert_eq!(e.exit_code(), 2);
    assert_eq!(e.to_string(), config::load(&path).unwrap_err().to_string());

    let missing = fx.0.join("absent.toml");
    let e = load_err(&missing);
    assert_eq!(e.exit_code(), 2);
    assert_eq!(
        e.to_string(),
        config::load(&missing).unwrap_err().to_string()
    );
}

#[test]
fn http_port_is_required() {
    let fx = Fixture::new("nohttp");
    let pw = fx.write("pw", "app-pw");
    let mon = fx.write("mon", "mon-pw");
    let e = load_err(&fx.site("", URL, "vps", &pw, &mon));
    assert_eq!(e.exit_code(), 2);
    assert!(e.to_string().contains("http.port: required"), "{e}");

    let e = load_err(&fx.site("[http]\n", URL, "vps", &pw, &mon));
    assert_eq!(e.exit_code(), 2);
    assert!(e.to_string().contains("http.port: required"), "{e}");
}

#[test]
fn any1_and_any2_are_reserved() {
    for mode in ["any1", "any2"] {
        let fx = Fixture::new(mode);
        let e = load_err(&fx.valid(URL, mode));
        assert_eq!(e.exit_code(), 2);
        assert!(e.to_string().contains("db.sync_mode: reserved"), "{e}");
    }
}

#[test]
fn url_without_scheme_separator_is_format() {
    let fx = Fixture::new("format");
    let e = load_err(&fx.valid("db.example:5432/toolaah", "vps"));
    assert_eq!(e.exit_code(), 2);
    assert!(e.to_string().contains("db.url: format"), "{e}");
    assert!(!e.to_string().contains("app-pw"), "{e}");
}

#[test]
fn missing_secret_file_exits_3() {
    let fx = Fixture::new("nosecret");
    let mon = fx.write("mon", "mon-pw");
    let absent = fx.0.join("absent-pw");
    let path = fx.site("[http]\nport = 8080\n", URL, "vps", &absent, &mon);
    let e = load_err(&path);
    assert_eq!(e.exit_code(), 3);
    let site = config::load(&path).unwrap();
    assert_eq!(e.to_string(), secrets::load(&site).unwrap_err().to_string());
    assert!(e.to_string().contains("db.password_file"), "{e}");
    assert!(e.to_string().contains("missing"), "{e}");
}

#[test]
fn empty_mon_secret_exits_3() {
    let fx = Fixture::new("emptymon");
    let pw = fx.write("pw", "app-pw");
    let mon = fx.write("mon", " \n");
    let e = load_err(&fx.site("[http]\nport = 8080\n", URL, "vps", &pw, &mon));
    assert_eq!(e.exit_code(), 3);
    assert!(e.to_string().contains("db.mon_password_file"), "{e}");
    assert!(e.to_string().contains("empty"), "{e}");
}

#[test]
fn debug_hides_passwords() {
    let fx = Fixture::new("debug");
    let cfg = app::load_config(&fx.valid(URL, "vps")).unwrap();
    let text = format!("{cfg:?}");
    assert!(!text.contains("app-pw"), "{text}");
    assert!(!text.contains("mon-pw"), "{text}");
    assert!(text.contains("0.0.0.0:8080"), "{text}");
}

#[test]
fn ai_adapter_url_is_mapped() {
    let fx = Fixture::new("ai");
    let pw = fx.write("pw", "app-pw");
    let mon = fx.write("mon", "mon-pw");
    let top = "[http]\nport = 8080\n[ai_adapter]\nurl = \"http://ai.example:8080\"\n";
    let cfg = app::load_config(&fx.site(top, URL, "vps", &pw, &mon)).unwrap();
    assert_eq!(cfg.ai_adapter_url, Some("http://ai.example:8080".into()));
    let text = format!("{cfg:?}");
    assert!(text.contains("ai_adapter_url"), "{text}");
    assert!(text.contains("http://ai.example:8080"), "{text}");
}

#[test]
fn no_ai_adapter_table_is_none() {
    let fx = Fixture::new("noai");
    let cfg = app::load_config(&fx.valid(URL, "vps")).unwrap();
    assert_eq!(cfg.ai_adapter_url, None);
    assert!(
        format!("{cfg:?}").contains("ai_adapter_url: None"),
        "{cfg:?}"
    );
}

#[tokio::test]
async fn start_sets_ai_adapter_from_config() {
    for (url, set) in [(Some("http://127.0.0.1:1"), true), (None, false)] {
        let mut st = common::startup(
            common::clock(),
            common::FakeConnector::ok(common::FakeMon::healthy()),
            |_, _| {},
        );
        st.config.ai_adapter_url = url.map(String::from);
        let app = common::spawn_app(st).await;
        assert_eq!(app.state.ports.ai_adapter.is_some(), set, "{url:?}");
        app.stop();
        assert_eq!(app.done.await.unwrap(), 0);
    }
}

#[tokio::test]
async fn connect_error_hides_passwords() {
    let cfg = StartConfig {
        db_url: "postgresql://toolaah_app:leak-app-pw@127.0.0.1:1/toolaah".into(),
        mon_url: "postgresql://toolaah_mon:leak-mon-pw@127.0.0.1:1/toolaah".into(),
        listen: "127.0.0.1:0".parse().unwrap(),
        standbys_needed: 0,
        sync_mode: config::SyncMode::Async,
        sync_standbys: vec!["vps".into()],
        ai_adapter_url: None,
    };
    let connector = PgConnector::new(Arc::new(SystemClock::new()));
    let Err(e) = connector.connect(&cfg).await else {
        panic!("connect to 127.0.0.1:1 succeeded");
    };
    let text = format!("{e} {e:?}");
    assert!(!text.contains("leak-app-pw"), "{text}");
    assert!(!text.contains("leak-mon-pw"), "{text}");
}

#[tokio::test]
async fn bad_url_error_hides_passwords() {
    // An unparsable port puts the URL through `PgConnectOptions::from_str`'s error path.
    let cfg = StartConfig {
        db_url: "postgresql://toolaah_app:leak-app-pw@127.0.0.1:notaport/toolaah".into(),
        mon_url: "postgresql://toolaah_mon:leak-mon-pw@127.0.0.1:1/toolaah".into(),
        listen: "127.0.0.1:0".parse().unwrap(),
        standbys_needed: 0,
        sync_mode: config::SyncMode::Async,
        sync_standbys: vec!["vps".into()],
        ai_adapter_url: None,
    };
    let connector = PgConnector::new(Arc::new(SystemClock::new()));
    let Err(e) = connector.connect(&cfg).await else {
        panic!("connect with a bad URL succeeded");
    };
    let text = format!("{e} {e:?}");
    assert!(!text.contains("leak-app-pw"), "{text}");
    assert!(!text.contains("leak-mon-pw"), "{text}");
}
