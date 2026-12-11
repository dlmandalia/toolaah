//! U4.01 Windows service host (M33; spec prod rule 2).
//!
//! `toolaah-service.exe` is what `install.ps1` registers with `sc.exe create`. The core binary
//! (`toolaah-core-bin`) does not speak the service control protocol, so this host does: the
//! Service Control Manager starts it, it starts `bin\toolaah-core-bin.exe --config site.toml`
//! from the same install as a child, reports Running, and stops the child when the SCM sends Stop
//! or Shutdown. When the child exits on its own, the service reports Stopped with the child's
//! exit code as a service-specific code, so `sc.exe query` shows why.
//!
//! Every path comes from where this exe sits (`<install>\bin\toolaah-service.exe`): no
//! arguments, no env vars (ADR-014). The child's stdout and stderr are appended to
//! `<install>\data\logs\core.log`, inside the install's data directory (NFR-15).
//!
//! Run by hand (not by the SCM) it prints a usage line and exits 2.
#![forbid(unsafe_code)]
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::{Path, PathBuf};

/// The files one install uses, all derived from the host exe's path.
// Off Windows only the tests use it.
#[cfg_attr(not(windows), allow(dead_code))]
#[derive(Debug, PartialEq, Eq)]
struct Layout {
    install: PathBuf,
    core: PathBuf,
    config: PathBuf,
    data: PathBuf,
    log: PathBuf,
}

#[cfg_attr(not(windows), allow(dead_code))]
impl Layout {
    /// `<install>\bin\<host exe>` gives the layout; an exe outside a `bin` folder gives `None`.
    fn from_exe(exe: &Path) -> Option<Layout> {
        let bin = exe.parent()?;
        if bin.file_name()? != "bin" {
            return None;
        }
        let install = bin.parent()?.to_path_buf();
        let data = install.join("data");
        Some(Layout {
            core: bin.join("toolaah-core-bin.exe"),
            config: install.join("site.toml"),
            log: data.join("logs").join("core.log"),
            data,
            install,
        })
    }

    /// The child's arguments: `--config <install>\site.toml`.
    fn core_args(&self) -> [&std::ffi::OsStr; 2] {
        ["--config".as_ref(), self.config.as_os_str()]
    }
}

const USAGE: &str =
    "toolaah-service runs only as a Windows service; use start.ps1, stop.ps1 and status.ps1";

#[cfg(not(windows))]
fn main() -> std::process::ExitCode {
    eprintln!("{USAGE}");
    std::process::ExitCode::from(2)
}

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    match host::start() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(_) => {
            eprintln!("{USAGE}");
            std::process::ExitCode::from(2)
        }
    }
}

#[cfg(windows)]
mod host {
    use std::ffi::OsString;
    use std::fs::{self, OpenOptions};
    use std::process::{Child, Command, Stdio};
    use std::sync::mpsc;
    use std::time::Duration;

    use windows_service::define_windows_service;
    use windows_service::service::{
        ServiceControl, ServiceControlAccept, ServiceExitCode, ServiceState, ServiceStatus,
        ServiceType,
    };
    use windows_service::service_control_handler::{self, ServiceControlHandlerResult};

    use super::Layout;

    /// How often the host checks whether the child has exited.
    const POLL: Duration = Duration::from_millis(500);

    define_windows_service!(ffi_service_main, service_main);

    /// Hands this process to the SCM; fails when it was not started by the SCM.
    pub fn start() -> windows_service::Result<()> {
        windows_service::service_dispatcher::start("toolaah", ffi_service_main)
    }

    fn service_main(args: Vec<OsString>) {
        // The SCM passes the registered service name first (toolaah, or a test name).
        let name = args
            .first()
            .cloned()
            .unwrap_or_else(|| OsString::from("toolaah"));
        let _ = run(&name);
    }

    fn status(state: ServiceState, exit: ServiceExitCode) -> ServiceStatus {
        ServiceStatus {
            service_type: ServiceType::OWN_PROCESS,
            current_state: state,
            controls_accepted: if state == ServiceState::Running {
                ServiceControlAccept::STOP | ServiceControlAccept::SHUTDOWN
            } else {
                ServiceControlAccept::empty()
            },
            exit_code: exit,
            checkpoint: 0,
            wait_hint: Duration::from_secs(10),
            process_id: None,
        }
    }

    fn run(name: &OsString) -> windows_service::Result<()> {
        let (stop_tx, stop_rx) = mpsc::channel();
        let handle = service_control_handler::register(name, move |control| match control {
            ServiceControl::Stop | ServiceControl::Shutdown => {
                let _ = stop_tx.send(());
                ServiceControlHandlerResult::NoError
            }
            ServiceControl::Interrogate => ServiceControlHandlerResult::NoError,
            _ => ServiceControlHandlerResult::NotImplemented,
        })?;
        let mut child = match std::env::current_exe()
            .ok()
            .as_deref()
            .and_then(Layout::from_exe)
        {
            Some(layout) => match spawn(&layout) {
                Ok(child) => child,
                Err(_) => {
                    return handle.set_service_status(status(
                        ServiceState::Stopped,
                        ServiceExitCode::ServiceSpecific(1),
                    ));
                }
            },
            None => {
                return handle.set_service_status(status(
                    ServiceState::Stopped,
                    ServiceExitCode::ServiceSpecific(1),
                ));
            }
        };
        handle.set_service_status(status(ServiceState::Running, ServiceExitCode::Win32(0)))?;
        let exit = loop {
            if stop_rx.recv_timeout(POLL).is_ok() {
                handle.set_service_status(status(
                    ServiceState::StopPending,
                    ServiceExitCode::Win32(0),
                ))?;
                let _ = child.kill();
                let _ = child.wait();
                break ServiceExitCode::Win32(0);
            }
            if let Ok(Some(code)) = child.try_wait() {
                break match code.code() {
                    Some(0) => ServiceExitCode::Win32(0),
                    Some(c) => ServiceExitCode::ServiceSpecific(c as u32),
                    None => ServiceExitCode::ServiceSpecific(1),
                };
            }
        };
        handle.set_service_status(status(ServiceState::Stopped, exit))
    }

    fn spawn(layout: &Layout) -> std::io::Result<Child> {
        if let Some(dir) = layout.log.parent() {
            fs::create_dir_all(dir)?;
        }
        let log = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&layout.log)?;
        Command::new(&layout.core)
            .args(layout.core_args())
            .current_dir(&layout.data)
            .stdin(Stdio::null())
            .stdout(log.try_clone()?)
            .stderr(log)
            .spawn()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn layout_from_exe_in_bin() {
        let root = Path::new("toolaah-pkgtest").join("toolaah");
        let exe = root.join("bin").join("toolaah-service.exe");
        let l = Layout::from_exe(&exe).unwrap();
        assert_eq!(l.install, root);
        assert_eq!(l.core, root.join("bin").join("toolaah-core-bin.exe"));
        assert_eq!(l.config, root.join("site.toml"));
        assert_eq!(l.data, root.join("data"));
        assert_eq!(l.log, root.join("data").join("logs").join("core.log"));
    }

    #[test]
    fn layout_refuses_exe_outside_bin() {
        let exe = Path::new("toolaah-pkgtest").join("toolaah-service.exe");
        assert_eq!(Layout::from_exe(&exe), None);
        assert_eq!(Layout::from_exe(Path::new("toolaah-service.exe")), None);
    }

    #[test]
    fn core_args_name_the_install_site_toml() {
        let root = Path::new("toolaah-pkgtest").join("toolaah");
        let l = Layout::from_exe(&root.join("bin").join("toolaah-service.exe")).unwrap();
        let args = l.core_args();
        assert_eq!(args[0], "--config");
        assert_eq!(Path::new(args[1]), root.join("site.toml"));
    }
}
