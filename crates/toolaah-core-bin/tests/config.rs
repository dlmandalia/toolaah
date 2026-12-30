//! U2.03 config + secrets: `site.toml` loading against `contracts/schemas/site.schema.json`,
//! secret files, no env (ADR-014; AT-NFR-23-a, AT-NFR-13-a, AT-NFR-6-a).

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use toolaah_core_bin::config::{self, Role, SiteConfig, StartupError, SyncMode};
use toolaah_core_bin::secrets::{self, Secret, Secrets};

const SENTINEL: &str = "S3CRET-SENTINEL";
/// Set only on the child run of `at_nfr_23_a`; names the fixture directory.
const CHILD_DIR: &str = "TOOLAAH_U203_CHILD_DIR";
const CHILD_MARK: &str = "U203-CHILD-RESULT:";

/// A fresh directory under the temp dir, removed on drop.
struct Fixture(PathBuf);

impl Fixture {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("toolaah-u203-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Fixture(dir)
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }

    fn write(&self, name: &str, text: &str) -> PathBuf {
        let path = self.path(name);
        fs::write(&path, text).unwrap();
        path
    }

    /// Writes both secret files and a `site.toml` whose `[db]` names them, with `extra_top`
    /// before `[db]` and `extra_db` inside it.
    fn site(&self, extra_top: &str, extra_db: &str) -> PathBuf {
        let pw = self.write_if_absent("pw", "app-pass\n");
        let mon = self.write_if_absent("mon", "  mon-pass\r\n");
        let text = format!(
            "role = \"primary\"\nsite = \"kitchen\"\n{extra_top}\n[db]\nurl = \"postgres://app@db:5432/toolaah\"\npassword_file = {pw:?}\nmon_password_file = {mon:?}\nsync_mode = \"vps\"\n{extra_db}\n",
            pw = pw.display().to_string(),
            mon = mon.display().to_string(),
        );
        self.write("site.toml", &text)
    }

    fn write_if_absent(&self, name: &str, text: &str) -> PathBuf {
        let path = self.path(name);
        if !path.exists() {
            fs::write(&path, text).unwrap();
        }
        path
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn load_err(path: &Path) -> StartupError {
    match config::load(path) {
        Ok(cfg) => panic!("expected an error for {}, got {cfg:?}", path.display()),
        Err(e) => e,
    }
}

fn secrets_err(cfg: &SiteConfig) -> StartupError {
    match secrets::load(cfg) {
        Ok(s) => panic!("expected a secrets error, got {s:?}"),
        Err(e) => e,
    }
}

/// The error text, `Display` and `Debug`, never holds the sentinel.
fn assert_no_leak(e: &StartupError) {
    let text = format!("{e} {e:?}");
    assert!(!text.contains(SENTINEL), "leak: {text}");
    assert!(!text.contains("app:"), "leak: {text}");
}

fn assert_config_err(e: &StartupError, key: &str) {
    assert_eq!(e.exit_code(), 2, "{e}");
    assert_eq!(e.key(), key, "{e}");
    assert_no_leak(e);
}

fn bad_toml(fx: &Fixture, text: &str) -> StartupError {
    load_err(&fx.write("bad.toml", text))
}

/// The base document with one line replaced or appended, for table-driven cases.
fn base_doc(fx: &Fixture) -> String {
    let pw = fx.write_if_absent("pw", "app-pass\n");
    let mon = fx.write_if_absent("mon", "mon-pass\n");
    format!(
        "role = \"primary\"\nsite = \"kitchen\"\n[db]\nurl = \"postgres://app@db/t\"\npassword_file = {:?}\nmon_password_file = {:?}\nsync_mode = \"vps\"\n",
        pw.display().to_string(),
        mon.display().to_string(),
    )
}

#[test]
fn at_nfr_23_a() {
    let fx = Fixture::new("nfr23");
    let site = fx.site("", "");
    let cfg = config::load(&site).unwrap();
    assert_eq!(cfg.role, Role::Primary);
    assert_eq!(cfg.site, "kitchen");

    for key in ["env", "environment", "env_file"] {
        let e = load_err(&fx.site(&format!("{key} = \"x\""), ""));
        assert_config_err(&e, key);
        assert!(e.to_string().contains("unknown_key"), "{e}");
        let e = load_err(&fx.site("", &format!("{key} = \"x\"")));
        assert_config_err(&e, &format!("db.{key}"));
        let e = load_err(&fx.site("", &format!("{key} = {{ a = 1 }}")));
        assert_config_err(&e, &format!("db.{key}"));
    }

    // Same site.toml, run in a child with and without conflicting env vars.
    fx.site("", "");
    let exe = std::env::current_exe().unwrap();
    let run = |vars: &[(&str, &str)]| -> String {
        let out = Command::new(&exe)
            .args([
                "env_child_probe",
                "--exact",
                "--nocapture",
                "--test-threads=1",
            ])
            .env(CHILD_DIR, &fx.0)
            .envs(vars.iter().copied())
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
        assert!(
            out.status.success(),
            "child failed: {stdout} {}",
            String::from_utf8_lossy(&out.stderr)
        );
        stdout
            .lines()
            .find_map(|l| l.split_once(CHILD_MARK).map(|(_, rest)| rest))
            .unwrap_or_else(|| panic!("no child result in {stdout}"))
            .to_string()
    };
    let plain = run(&[]);
    let noisy = run(&[
        ("ROLE", "wa"),
        ("SITE", "other"),
        ("TOOLAAH_SITE", "other"),
        ("TOOLAAH_ROLE", "standby"),
        ("DB_URL", "postgres://u:p@h/db"),
        ("DATABASE_URL", "postgres://u:p@h/db"),
        ("SYNC_MODE", "async"),
        ("DB_PASSWORD", "from-env"),
        ("PGPASSWORD", "from-env"),
    ]);
    assert_eq!(plain, noisy);
    assert_eq!(plain, child_line(&cfg, &secrets::load(&cfg).unwrap()));
}

fn child_line(cfg: &SiteConfig, s: &Secrets) -> String {
    format!(
        "{cfg:?}|{}|{}",
        s.password.expose(),
        s.mon_password.expose()
    )
}

/// Child half of `at_nfr_23_a`; a no-op unless that test started this process.
#[test]
fn env_child_probe() {
    let Some(dir) = std::env::var_os(CHILD_DIR) else {
        return;
    };
    let cfg = config::load(&Path::new(&dir).join("site.toml")).unwrap();
    let s = secrets::load(&cfg).unwrap();
    println!("{CHILD_MARK}{}", child_line(&cfg, &s));
}

#[test]
fn at_nfr_13_a() {
    let fx = Fixture::new("nfr13");

    let e = load_err(&fx.site("", &format!("password = \"{SENTINEL}\"")));
    assert_config_err(&e, "db.password");
    let e = load_err(&fx.site("", &format!("mon_password = \"{SENTINEL}\"")));
    assert_config_err(&e, "db.mon_password");
    for key in ["password", "token"] {
        let e = load_err(&fx.site(&format!("{key} = \"{SENTINEL}\""), ""));
        assert_config_err(&e, key);
    }

    let doc = base_doc(&fx).replace(
        "postgres://app@db/t",
        &format!("postgres://app:{SENTINEL}@h/d"),
    );
    let e = bad_toml(&fx, &doc);
    assert_config_err(&e, "db.url");
    assert!(e.to_string().contains("no_credentials"), "{e}");

    let doc = base_doc(&fx) + &format!("[ai_adapter]\nurl = \"http://app:{SENTINEL}@ai:8080/\"\n");
    let e = bad_toml(&fx, &doc);
    assert_config_err(&e, "ai_adapter.url");
    assert!(e.to_string().contains("no_credentials"), "{e}");

    // Secret files: missing, empty, whitespace-only -> exit 3 naming key and path.
    let cfg = config::load(&fx.site("", "")).unwrap();
    let mut missing = cfg.clone();
    missing.db.password_file = fx.path("nope");
    let e = secrets_err(&missing);
    assert_eq!(e.exit_code(), 3, "{e}");
    assert_eq!(e.key(), "db.password_file");
    assert!(
        e.to_string()
            .contains(&fx.path("nope").display().to_string()),
        "{e}"
    );
    assert_no_leak(&e);

    for (name, text) in [("empty", ""), ("blank", " \r\n\t\n")] {
        let mut c = cfg.clone();
        c.db.mon_password_file = fx.write(name, text);
        let e = secrets_err(&c);
        assert_eq!(e.exit_code(), 3, "{e}");
        assert_eq!(e.key(), "db.mon_password_file");
        assert!(
            e.to_string().contains(&fx.path(name).display().to_string()),
            "{e}"
        );
        assert!(e.to_string().contains("empty"), "{e}");
        assert_no_leak(&e);
    }

    let mut dir = cfg.clone();
    dir.db.password_file = fx.0.clone();
    let e = secrets_err(&dir);
    assert_eq!((e.exit_code(), e.key()), (3, "db.password_file"));

    let mut bin = cfg.clone();
    bin.db.password_file = fx.path("bin");
    fs::write(fx.path("bin"), [0xff, 0xfe, 0x00]).unwrap();
    let e = secrets_err(&bin);
    assert_eq!((e.exit_code(), e.key()), (3, "db.password_file"));

    // Secrets come only from the named files, trimmed.
    let s = secrets::load(&cfg).unwrap();
    assert_eq!(s.password.expose(), "app-pass");
    assert_eq!(s.mon_password.expose(), "mon-pass");
}

#[test]
fn at_nfr_6_a() {
    let fx = Fixture::new("nfr6");
    let site = fx.site("", "");
    fs::write(fx.path("pw"), format!("{SENTINEL}\n")).unwrap();
    let cfg = config::load(&site).unwrap();
    let secrets = secrets::load(&cfg).unwrap();
    let secret: &Secret = &secrets.password;
    for text in [
        format!("{secrets:?}"),
        format!("{secrets:#?}"),
        format!("{secret}"),
        format!("{secret:?}"),
    ] {
        assert!(!text.contains(SENTINEL), "leak: {text}");
        assert!(text.contains("***"), "{text}");
    }
    assert_eq!(format!("{secret}"), "***");
    assert_eq!(format!("{secret:?}"), "***");
    assert_eq!(secret.expose(), SENTINEL);

    // Invalid TOML whose broken line holds the sentinel.
    let e = bad_toml(
        &fx,
        &format!("role = \"primary\"\nsite = \"{SENTINEL}\" junk\n"),
    );
    assert_eq!(e.exit_code(), 2);
    assert_no_leak(&e);
    let e = bad_toml(&fx, &format!("role = \"primary\"\n{SENTINEL} = = \"x\"\n"));
    assert_no_leak(&e);
    let e = bad_toml(&fx, &format!("site = \"{SENTINEL}\nrole = 1\n"));
    assert_no_leak(&e);
    let e = bad_toml(
        &fx,
        &format!("site = \"{SENTINEL}\"\nsite = \"{SENTINEL}\"\n"),
    );
    assert_no_leak(&e);

    // Wrong-type values holding the sentinel.
    let doc = base_doc(&fx).replace("site = \"kitchen\"", &format!("site = [\"{SENTINEL}\"]"));
    let e = bad_toml(&fx, &doc);
    assert_config_err(&e, "site");
    let doc = base_doc(&fx) + &format!("[http]\nport = \"{SENTINEL}\"\n");
    let e = bad_toml(&fx, &doc);
    assert_config_err(&e, "http.port");
    let doc = base_doc(&fx).replace("role = \"primary\"", &format!("role = \"{SENTINEL}\""));
    let e = bad_toml(&fx, &doc);
    assert_config_err(&e, "role");
    let doc = base_doc(&fx).replace(
        "sync_mode = \"vps\"",
        &format!("sync_mode = \"{SENTINEL}\""),
    );
    let e = bad_toml(&fx, &doc);
    assert_config_err(&e, "db.sync_mode");
}

#[test]
fn core_bin_config_secrets_smoke() {
    let fx = Fixture::new("smoke");
    let cfg = config::load(&fx.site("", "")).unwrap();
    assert_eq!(cfg.role, Role::Primary);
    assert_eq!(cfg.site, "kitchen");
    assert_eq!(cfg.http, None);
    assert_eq!(cfg.ai_adapter, None);
    assert_eq!(cfg.tailnet, None);
    assert_eq!(cfg.paths, None);
    assert_eq!(cfg.db.url, "postgres://app@db:5432/toolaah");
    assert_eq!(cfg.db.password_file, fx.path("pw"));
    assert_eq!(cfg.db.mon_password_file, fx.path("mon"));
    assert_eq!(
        (cfg.db.pool.writes, cfg.db.pool.reads, cfg.db.pool.outbox),
        (8, 6, 2)
    );
    assert_eq!(cfg.db.lock_timeout_ms, 1000);
    assert_eq!(cfg.db.sync_standbys, vec!["vps".to_string()]);
    assert_eq!(cfg.db.sync_mode, SyncMode::Vps);
    assert_eq!(
        (
            cfg.limits.concurrency,
            cfg.limits.body_bytes,
            cfg.limits.file_bytes,
            cfg.limits.chunk_bytes
        ),
        (64, 524288, 10485760, 65536)
    );
    let s = secrets::load(&cfg).unwrap();
    assert_eq!(s.password.expose(), "app-pass");
    assert_eq!(s.mon_password.expose(), "mon-pass");

    // Partial tables fill the rest per field.
    let cfg = config::load(&fx.site("[limits]\nbody_bytes = 7", "[db.pool]\nreads = 3")).unwrap();
    assert_eq!(
        (cfg.db.pool.writes, cfg.db.pool.reads, cfg.db.pool.outbox),
        (8, 3, 2)
    );
    assert_eq!(
        (
            cfg.limits.concurrency,
            cfg.limits.body_bytes,
            cfg.limits.file_bytes,
            cfg.limits.chunk_bytes
        ),
        (64, 7, 10485760, 65536)
    );

    // Every optional table and key.
    let pw = fx.path("pw").display().to_string();
    let mon = fx.path("mon").display().to_string();
    let full = format!(
        "role = \"standby\"\nsite = \"vps\"\n[http]\nport = 8443\n[db]\nurl = \"postgres://db/t\"\npassword_file = {pw:?}\nmon_password_file = {mon:?}\nlock_timeout_ms = 250\nsync_standbys = [\"vps\", \"home\"]\nsync_mode = \"any1\"\n[db.pool]\nwrites = 4\nreads = 3\noutbox = 1\n[ai_adapter]\nurl = \"http://ai:8080/\"\n[tailnet]\nhost = \"kitchen-vps\"\n[limits]\nconcurrency = 32\nbody_bytes = 1024\nfile_bytes = 2048\nchunk_bytes = 512\n[paths]\n"
    );
    let cfg = config::load(&fx.write("full.toml", &full)).unwrap();
    let want = SiteConfig {
        role: Role::Standby,
        site: "vps".into(),
        http: Some(config::Http { port: Some(8443) }),
        db: config::Db {
            url: "postgres://db/t".into(),
            password_file: fx.path("pw"),
            mon_password_file: fx.path("mon"),
            pool: config::Pool {
                writes: 4,
                reads: 3,
                outbox: 1,
            },
            lock_timeout_ms: 250,
            sync_standbys: vec!["vps".into(), "home".into()],
            sync_mode: SyncMode::Any1,
        },
        ai_adapter: Some(config::AiAdapter {
            url: "http://ai:8080/".into(),
        }),
        tailnet: Some(config::Tailnet {
            host: Some("kitchen-vps".into()),
        }),
        limits: config::Limits {
            concurrency: 32,
            body_bytes: 1024,
            file_bytes: 2048,
            chunk_bytes: 512,
        },
        paths: Some(config::Paths {}),
    };
    assert_eq!(cfg, want);

    // Empty optional tables.
    let cfg = config::load(&fx.site("[http]\n[tailnet]", "")).unwrap();
    assert_eq!(cfg.http, Some(config::Http { port: None }));
    assert_eq!(cfg.tailnet, Some(config::Tailnet { host: None }));

    for (text, role) in [
        ("primary", Role::Primary),
        ("standby", Role::Standby),
        ("wa", Role::Wa),
    ] {
        let doc = base_doc(&fx).replace("role = \"primary\"", &format!("role = \"{text}\""));
        assert_eq!(config::load(&fx.write("r.toml", &doc)).unwrap().role, role);
    }
    for (text, mode) in [
        ("async", SyncMode::Async),
        ("vps", SyncMode::Vps),
        ("any1", SyncMode::Any1),
        ("any2", SyncMode::Any2),
        ("single_node", SyncMode::SingleNode),
    ] {
        let doc = base_doc(&fx).replace("sync_mode = \"vps\"", &format!("sync_mode = \"{text}\""));
        assert_eq!(
            config::load(&fx.write("m.toml", &doc))
                .unwrap()
                .db
                .sync_mode,
            mode
        );
    }
}

#[test]
fn config_rejects_schema_violations() {
    let fx = Fixture::new("schema");
    let base = base_doc(&fx);
    let without = |line: &str| -> String {
        assert!(base.contains(line), "{line}");
        base.replace(&format!("{line}\n"), "")
    };
    let with = |from: &str, to: &str| -> String {
        assert!(base.contains(from), "{from}");
        base.replace(from, to)
    };
    let plus = |extra: &str| -> String { format!("{base}{extra}\n") };

    let pw_line = base
        .lines()
        .find(|l| l.starts_with("password_file"))
        .unwrap()
        .to_string();
    let mon_line = base
        .lines()
        .find(|l| l.starts_with("mon_password_file"))
        .unwrap()
        .to_string();
    let cases: Vec<(String, &str, &str)> = vec![
        (without("role = \"primary\""), "role", "required"),
        (without("site = \"kitchen\""), "site", "required"),
        (
            "role = \"primary\"\nsite = \"kitchen\"\n".into(),
            "db",
            "required",
        ),
        (
            without("url = \"postgres://app@db/t\""),
            "db.url",
            "required",
        ),
        (without(&pw_line), "db.password_file", "required"),
        (without(&mon_line), "db.mon_password_file", "required"),
        (without("sync_mode = \"vps\""), "db.sync_mode", "required"),
        (with("\"primary\"", "\"prod\""), "role", "enum"),
        (with("\"vps\"", "\"sync\""), "db.sync_mode", "enum"),
        (with("role = \"primary\"", "role = 1"), "role", "type"),
        (plus("[http]\nport = 0"), "http.port", "range"),
        (plus("[http]\nport = 65536"), "http.port", "range"),
        (plus("[http]\nport = -1"), "http.port", "range"),
        (plus("[http]\nport = 80.5"), "http.port", "type"),
        (
            plus("[limits]\nconcurrency = 0"),
            "limits.concurrency",
            "range",
        ),
        (
            plus("[limits]\nbody_bytes = 0"),
            "limits.body_bytes",
            "range",
        ),
        (
            plus("[limits]\nfile_bytes = 0"),
            "limits.file_bytes",
            "range",
        ),
        (
            plus("[limits]\nchunk_bytes = 0"),
            "limits.chunk_bytes",
            "range",
        ),
        (plus("[db.pool]\nwrites = 0"), "db.pool.writes", "range"),
        (plus("[db.pool]\nreads = 0"), "db.pool.reads", "range"),
        (plus("[db.pool]\noutbox = 0"), "db.pool.outbox", "range"),
        (plus("lock_timeout_ms = 0"), "db.lock_timeout_ms", "range"),
        (plus("lock_timeout_ms = true"), "db.lock_timeout_ms", "type"),
        (
            with("site = \"kitchen\"", "site = \"\""),
            "site",
            "min_length",
        ),
        (
            with("url = \"postgres://app@db/t\"", "url = \"\""),
            "db.url",
            "min_length",
        ),
        (
            with(&pw_line, "password_file = \"\""),
            "db.password_file",
            "min_length",
        ),
        (
            with(&mon_line, "mon_password_file = \"\""),
            "db.mon_password_file",
            "min_length",
        ),
        (plus("sync_standbys = []"), "db.sync_standbys", "min_items"),
        (
            plus("sync_standbys = [\"\"]"),
            "db.sync_standbys[0]",
            "min_length",
        ),
        (
            plus("sync_standbys = [\"vps\", 2]"),
            "db.sync_standbys[1]",
            "type",
        ),
        (plus("sync_standbys = \"vps\""), "db.sync_standbys", "type"),
        (
            plus("[paths]\ndata = \"/var/lib\""),
            "paths.data",
            "unknown_key",
        ),
        (format!("paths = 1\n{base}"), "paths", "type"),
        (format!("extra = 1\n{base}"), "extra", "unknown_key"),
        (plus("extra = 1"), "db.extra", "unknown_key"),
        (plus("[db.pool]\nextra = 1"), "db.pool.extra", "unknown_key"),
        (plus("[http]\nhost = \"x\""), "http.host", "unknown_key"),
        (
            plus("[ai_adapter]\nurl = \"http://ai/\"\nkey = \"x\""),
            "ai_adapter.key",
            "unknown_key",
        ),
        (
            plus("[tailnet]\nauth_key = \"x\""),
            "tailnet.auth_key",
            "unknown_key",
        ),
        (plus("[tailnet]\nhost = \"\""), "tailnet.host", "min_length"),
        (plus("[limits]\nrps = 1"), "limits.rps", "unknown_key"),
        (format!("http = 8080\n{base}"), "http", "type"),
        (
            "role = \"primary\"\nsite = \"kitchen\"\ndb = 1\n".into(),
            "db",
            "type",
        ),
        (plus("[ai_adapter]"), "ai_adapter.url", "required"),
        (
            plus("[ai_adapter]\nurl = \"\""),
            "ai_adapter.url",
            "min_length",
        ),
        (plus("[ai_adapter]\nurl = 5"), "ai_adapter.url", "type"),
        ("role = \"primary\"\nsite = [\n".into(), "config", "syntax"),
    ];
    for (doc, key, rule) in &cases {
        let e = bad_toml(&fx, doc);
        assert_config_err(&e, key);
        assert!(e.to_string().contains(rule), "{key}: {e}");
    }

    // File-level errors.
    let e = load_err(&fx.path("absent.toml"));
    assert_config_err(&e, "config");
    let e = load_err(&fx.0);
    assert_config_err(&e, "config");
    fs::write(fx.path("latin1.toml"), [b's', b'=', b'"', 0xe9, b'"']).unwrap();
    let e = load_err(&fx.path("latin1.toml"));
    assert_config_err(&e, "config");

    // A syntax error reports its line and column.
    let e = bad_toml(&fx, "role = \"primary\"\nsite = = 1\n");
    assert!(e.to_string().contains("line 2"), "{e}");
}

/// CR-209: `[wa]` is the bridge's table. Core validates it and keeps nothing from it.
#[test]
fn config_validates_wa_and_ignores_it() {
    let fx = Fixture::new("wa");
    let base = base_doc(&fx);
    let wa = "[wa]\ncore_url = \"http://core:8080\"\ntoken_file = \"/run/secrets/core_bridge_token\"\ngowa_url = \"http://gowa:3000\"\nqueue_dir = \"/var/lib/toolaah/waqueue\"\n";
    let plain = config::load(&fx.write("plain.toml", &base)).unwrap();
    for extra in [
        "",
        "outbound_enabled = false\n",
        "outbound_enabled = true\n",
    ] {
        let path = fx.write("wa.toml", &format!("{base}{wa}{extra}"));
        assert_eq!(config::load(&path).unwrap(), plain, "{extra}");
    }

    let with = |from: &str, to: &str| -> String {
        assert!(wa.contains(from), "{from}");
        format!("{base}{}", wa.replace(from, to))
    };
    let plus = |extra: &str| -> String { format!("{base}{wa}{extra}\n") };
    let cases: Vec<(String, &str, &str)> = vec![
        (
            plus(&format!("token = \"{SENTINEL}\"")),
            "wa.token",
            "unknown_key",
        ),
        (
            plus(&format!("listen = \"{SENTINEL}\"")),
            "wa.listen",
            "unknown_key",
        ),
        (
            with("core_url = \"http://core:8080\"\n", ""),
            "wa.core_url",
            "required",
        ),
        (
            with(
                "queue_dir = \"/var/lib/toolaah/waqueue\"",
                "queue_dir = \"\"",
            ),
            "wa.queue_dir",
            "min_length",
        ),
        (
            with(
                "token_file = \"/run/secrets/core_bridge_token\"",
                "token_file = 1",
            ),
            "wa.token_file",
            "type",
        ),
        (
            plus("outbound_enabled = \"true\""),
            "wa.outbound_enabled",
            "type",
        ),
        (
            with(
                "http://gowa:3000",
                &format!("http://app:{SENTINEL}@gowa:3000"),
            ),
            "wa.gowa_url",
            "no_credentials",
        ),
        (
            with(
                "http://core:8080",
                &format!("http://app:{SENTINEL}@core:8080"),
            ),
            "wa.core_url",
            "no_credentials",
        ),
        (format!("wa = 1\n{base}"), "wa", "type"),
    ];
    for (doc, key, rule) in &cases {
        let e = bad_toml(&fx, doc);
        assert_config_err(&e, key);
        assert!(e.to_string().contains(rule), "{key}: {e}");
    }
}
