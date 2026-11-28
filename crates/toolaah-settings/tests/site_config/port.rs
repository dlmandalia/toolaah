//! `FileSiteConfig` implements the M04 `SiteConfig` port; a consumer cannot tell it from the mock.

use toolaah_ports::{Error, MockSiteConfig, Role, Site, SiteConfig};
use toolaah_settings::site_config::FileSiteConfig;

use crate::{Fixture, MINIMAL, TestResult, expect_ok};

/// A consumer that only sees the port.
fn site_of(cfg: &dyn SiteConfig, path: &str) -> Result<Site, Error> {
    cfg.load(path)
}

#[test]
fn site_config_implements_port_against_mock() -> TestResult {
    let fx = Fixture::new("port")?;
    let path = fx.write("site.toml", MINIMAL)?;

    let mut mock = MockSiteConfig::new();
    let want = path.clone();
    mock.expect_load()
        .withf(move |p: &str| p == want)
        .times(1)
        .returning(|_| Ok(Site::new(Role::Primary, "hq")));

    let from_mock = expect_ok(site_of(&mock, &path))?;
    let from_file = expect_ok(site_of(&FileSiteConfig, &path))?;
    if from_mock != from_file {
        return Err(format!("mock {from_mock:?} != file {from_file:?}"));
    }
    Ok(())
}
