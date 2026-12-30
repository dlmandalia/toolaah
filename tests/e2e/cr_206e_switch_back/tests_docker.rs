//! Real-Docker cases on a throwaway stand-in stack (see stack.rs). Ignored
//! by default; they fail, never skip, without Docker.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use super::stack::*;
use super::support::*;
use regex::Regex;
use std::collections::BTreeSet;

fn done_re(project: &str) -> Regex {
    let pg = regex::escape(&format!("{project}_pgdata"));
    Regex::new(&format!(
        r"(?m)^switch-back: done; toolaah stopped; database volume {pg} archived as (\S+) \((\d+) files, (\d+) bytes\); {pg} kept; nothing deleted$"
    ))
    .unwrap()
}

fn noop_line(arch: &str) -> String {
    format!("switch-back: already switched back; archive volume {arch}; nothing changed")
}

/// Splits a manifest into (entries, regular files).
fn counts(manifest: &str) -> (usize, usize) {
    let entries = manifest.lines().filter(|l| l.contains('|')).count();
    let files = manifest
        .lines()
        .filter(|l| l.starts_with("regular"))
        .count();
    (entries, files)
}

/// d01 (req 3, 4, 6, 7; check `switch_back_keeps_volume`): a default run
/// stops P, makes exactly one labelled archive holding the marker, keeps
/// every volume, records the archive, and leaves the decoys alone.
#[test]
#[ignore = "needs Docker"]
fn d01_switch_back_keeps_volume() {
    let s = Stack::new("d01");
    let ids = s.project_ids();
    assert_eq!(ids.len(), 3, "stand-in stack has 3 containers");
    let vols_before = s.volumes();
    let nets_before = s.networks();
    let others_before = s.others();
    let pin_before = std::fs::read(s.state.join("current.pin")).unwrap();

    let (r, _) = s.switch_back(&[], &Inject::default());
    assert_eq!(r.code, Some(0), "switch-back exit 0\n{}", r.show());
    let caps = done_re(&s.project)
        .captures(&r.stdout)
        .unwrap_or_else(|| panic!("the done line is missing or wrong\n{}", r.show()));
    let arch = caps[1].to_string();
    let n: usize = caps[2].parse().unwrap();
    let bytes: u64 = caps[3].parse().unwrap();
    let stamp = Regex::new(&format!(
        "^{}_switchback_(\\d{{8}}T\\d{{6}}Z)$",
        regex::escape(&s.pgdata())
    ))
    .unwrap();
    let st = stamp.captures(&arch).unwrap_or_else(|| {
        panic!("default archive name must be <pgdata>_switchback_<UTC stamp>, got {arch}")
    })[1]
        .to_string();

    // Stopped, not removed.
    assert_eq!(
        s.project_ids(),
        ids,
        "project containers must still exist (never removed)"
    );
    for st in Stack::statuses(&ids) {
        assert_ne!(
            st, "running",
            "no project container may be running after switch-back"
        );
    }

    // Exactly one new volume, the printed archive; nothing deleted.
    let vols_after = s.volumes();
    let gone: Vec<_> = vols_before.difference(&vols_after).collect();
    assert!(gone.is_empty(), "volumes deleted: {gone:?}");
    let new: BTreeSet<_> = vols_after.difference(&vols_before).cloned().collect();
    assert_eq!(
        new,
        BTreeSet::from([arch.clone()]),
        "exactly one new volume, the printed archive"
    );
    assert!(Stack::volume_exists(&s.pgdata()), "original pgdata kept");
    assert!(Stack::volume_exists(&s.waqueue()), "waqueue kept");
    assert!(
        Stack::volume_exists(&s.decoy_volume),
        "unrelated volume kept"
    );
    let labels = Stack::labels(&arch);
    assert_eq!(
        labels.get("toolaah.switch-back.source"),
        Some(&s.pgdata()),
        "source label: {labels:?}"
    );
    assert_eq!(
        labels.get("toolaah.switch-back.at"),
        Some(&st),
        "at label = the UTC stamp: {labels:?}"
    );
    assert!(
        !labels.keys().any(|k| k.starts_with("com.docker.compose.")),
        "the archive must carry no com.docker.compose.* label: {labels:?}"
    );
    let proj_vols = docker_ok(&[
        "volume",
        "ls",
        "-q",
        "--filter",
        &format!("label=com.docker.compose.project={}", s.project),
        "--filter",
        "label=com.docker.compose.volume=pgdata",
    ]);
    assert_eq!(
        proj_vols.trim(),
        s.pgdata(),
        "the project still owns exactly its original pgdata"
    );

    // No throwaway container left behind.
    let on_arch = docker_ok(&[
        "ps",
        "-aq",
        "--no-trunc",
        "--filter",
        &format!("volume={arch}"),
    ]);
    assert!(
        on_arch.trim().is_empty(),
        "no container may be left on the archive: {on_arch}"
    );
    let on_src: BTreeSet<String> = docker_ok(&[
        "ps",
        "-aq",
        "--no-trunc",
        "--filter",
        &format!("volume={}", s.pgdata()),
    ])
    .lines()
    .map(str::to_string)
    .collect();
    assert!(
        on_src.iter().all(|c| ids.contains(c)),
        "only the project's own container may use pgdata afterwards: {on_src:?}"
    );

    // Verified copy: same tree as the (now stopped) original.
    let m_src = Stack::manifest(&s.pgdata(), false);
    let m_arch = Stack::manifest(&arch, false);
    assert!(
        m_src == m_arch,
        "the archive is not an exact copy of {}",
        s.pgdata()
    );
    let (entries, files) = counts(&m_src);
    assert!(
        n >= files.min(1) && n <= entries && n > 0,
        "files count {n} vs {files} files / {entries} entries"
    );
    assert!(bytes > 0, "bytes must be > 0");

    // Record.
    assert_eq!(
        s.switched_back(),
        Some(vec![arch.clone()]),
        "switched-back holds one line, the archive"
    );
    let names: BTreeSet<String> = Stack::state_snap(&s.state).into_keys().collect();
    assert_eq!(
        names,
        BTreeSet::from(["current.pin".to_string(), "switched-back".to_string()]),
        "state dir: only current.pin and switched-back, no temp files"
    );
    assert_eq!(
        std::fs::read(s.state.join("current.pin")).unwrap(),
        pin_before,
        "current.pin unchanged"
    );

    // Decoys.
    assert_eq!(
        s.others(),
        others_before,
        "sheet and neighbour containers must be untouched"
    );
    assert_eq!(s.networks(), nets_before, "networks unchanged");
    for st in Stack::statuses(&Stack::ids_of_project(&s.neighbour)) {
        assert_eq!(st, "running", "neighbour project still running");
    }

    // Every docker call was safe.
    assert_calls_safe(&s.calls(), &s.pgdata(), &arch, true);
    assert!(
        !r.stdout.contains("password") && !r.stderr.contains("password"),
        "no secret in output"
    );

    // The marker is in the archive (read last: postgres writes to it).
    assert_eq!(
        s.read_marker(&arch),
        s.marker,
        "marker row readable from the archive"
    );
}

/// d02 (req 8): a second run is a no-op that changes nothing and does not
/// call stop.sh; after a restart a run makes a fresh, second archive.
#[test]
#[ignore = "needs Docker"]
fn d02_second_run_noop_then_fresh_after_restart() {
    let s = Stack::new("d02");
    let (r, _) = s.switch_back(&[], &Inject::default());
    assert_eq!(r.code, Some(0), "first run\n{}", r.show());
    let arch1 = done_re(&s.project).captures(&r.stdout).unwrap()[1].to_string();

    let ids = s.project_ids();
    let snap = Stack::snap(&ids);
    let others = s.others();
    let vols = s.volumes();
    let state = Stack::state_snap(&s.state);
    s.clear_calls();
    std::thread::sleep(std::time::Duration::from_millis(1100));

    let (r2, _) = s.switch_back(&[], &Inject::default());
    assert_eq!(r2.code, Some(0), "second run exit 0\n{}", r2.show());
    assert!(
        r2.stdout.contains(&noop_line(&arch1)),
        "second run must say {:?}\n{}",
        noop_line(&arch1),
        r2.show()
    );
    assert!(
        !r2.stdout.contains("switch-back: done;"),
        "second run must not switch back again\n{}",
        r2.show()
    );
    assert_eq!(Stack::snap(&ids), snap, "containers unchanged by the no-op");
    assert_eq!(s.others(), others, "decoys unchanged by the no-op");
    assert_eq!(s.volumes(), vols, "volumes unchanged by the no-op");
    assert_eq!(
        Stack::state_snap(&s.state),
        state,
        "state dir unchanged by the no-op"
    );
    for c in s.calls() {
        let sub = subcommand(&c);
        let mutating = matches!(
            sub.as_slice(),
            ["run", ..]
                | ["create", ..]
                | ["stop", ..]
                | ["start", ..]
                | ["volume", "create"]
                | ["container", "run" | "stop" | "create"]
        ) || (c.first().map(String::as_str) == Some("compose")
            && c.iter()
                .any(|a| matches!(a.as_str(), "stop" | "up" | "start" | "create" | "restart")));
        assert!(
            !mutating,
            "the no-op must not call stop.sh or create anything: docker {}",
            c.join(" ")
        );
    }

    // Restart, then a fresh switch-back.
    s.compose_cmd(&s.project, &s.compose, &["start"]);
    for st in Stack::statuses(&ids) {
        assert_eq!(st, "running", "stack restarted");
    }
    std::thread::sleep(std::time::Duration::from_millis(1100));
    let (r3, _) = s.switch_back(&[], &Inject::default());
    assert_eq!(r3.code, Some(0), "run after restart\n{}", r3.show());
    let arch2 = done_re(&s.project).captures(&r3.stdout).unwrap_or_else(|| {
        panic!(
            "after a restart the run must do a fresh switch-back\n{}",
            r3.show()
        )
    })[1]
        .to_string();
    assert_ne!(arch1, arch2, "a fresh switch-back uses a new archive name");
    assert!(Stack::volume_exists(&arch1), "the first archive is kept");
    assert!(Stack::volume_exists(&arch2), "the second archive exists");
    assert_eq!(
        s.switched_back(),
        Some(vec![arch1.clone(), arch2.clone()]),
        "switched-back appends"
    );
    let (r4, _) = s.switch_back(&[], &Inject::default());
    assert_eq!(r4.code, Some(0), "{}", r4.show());
    assert!(
        r4.stdout.contains(&noop_line(&arch2)),
        "no-op names the last archive\n{}",
        r4.show()
    );
}

/// d03 (req 2, 3): refusals are decided before anything is stopped or
/// created. Missing project, missing or ambiguous pgdata volume, an
/// existing archive name, and stop.sh's own exit 4 (no pin) each exit 4
/// and change nothing.
#[test]
#[ignore = "needs Docker"]
fn d03_refusals_change_nothing() {
    let s = Stack::new("d03");
    let ids = s.project_ids();

    let check = |what: &str,
                 run: &dyn Fn() -> Run,
                 must_name: Option<&str>,
                 state_dir: &std::path::Path| {
        let snap = Stack::snap(&ids);
        let others = s.others();
        let vols = s.volumes();
        let st = Stack::state_snap(state_dir);
        s.clear_calls();
        let r = run();
        assert_eq!(r.code, Some(4), "{what}: exit 4\n{}", r.show());
        if let Some(n) = must_name {
            assert!(
                r.stderr.contains(n),
                "{what}: stderr must name {n}\n{}",
                r.show()
            );
        }
        assert!(
            !r.stdout.contains("switch-back: done"),
            "{what}\n{}",
            r.show()
        );
        assert_eq!(
            Stack::snap(&ids),
            snap,
            "{what}: project containers unchanged"
        );
        for x in Stack::statuses(&ids) {
            assert_eq!(x, "running", "{what}: nothing stopped");
        }
        assert_eq!(s.others(), others, "{what}: decoys unchanged");
        assert_eq!(s.volumes(), vols, "{what}: volume list unchanged");
        assert_eq!(
            Stack::state_snap(state_dir),
            st,
            "{what}: state dir unchanged"
        );
        assert_eq!(s.switched_back(), None, "{what}: nothing recorded");
        for c in s.calls() {
            let sub = subcommand(&c);
            let mutating = matches!(
                sub.as_slice(),
                ["run", ..]
                    | ["create", ..]
                    | ["stop", ..]
                    | ["kill", ..]
                    | ["volume", "create"]
                    | ["container", "run" | "stop" | "create" | "kill"]
            ) || (c.first().map(String::as_str) == Some("compose")
                && c.iter()
                    .any(|a| matches!(a.as_str(), "stop" | "up" | "start" | "create" | "kill")));
            assert!(
                !mutating,
                "{what}: mutating docker call: docker {}",
                c.join(" ")
            );
        }
    };

    let nothere = format!("{}-nothere", s.project);
    check(
        "unknown project",
        &|| {
            s.switch_back_with(&nothere, &s.state, &[], &Inject::default())
                .0
        },
        None,
        &s.state,
    );

    let taken = format!("{}_pgdata_taken", s.project);
    s.track_volume(&taken);
    docker_ok(&["volume", "create", &taken]);
    check(
        "existing --archive",
        &|| s.switch_back(&["--archive", &taken], &Inject::default()).0,
        Some(&taken),
        &s.state,
    );

    // A project with containers but no pgdata volume.
    let novol = s.extra_project(
        "novol",
        &format!(
            "name: @NAME@\nservices:\n  toolaah-postgres:\n    image: {}\n    command: [\"sh\", \"-c\", \"trap 'exit 0' TERM; while :; do sleep 1; done\"]\n",
            images().bb
        ),
    );
    let novol_state = s.work.path().join("state-novol");
    std::fs::create_dir_all(&novol_state).unwrap();
    std::fs::copy(&s.pin, novol_state.join("current.pin")).unwrap();
    let novol_ids = Stack::ids_of_project(&novol);
    check(
        "project without pgdata volume",
        &|| {
            s.switch_back_with(&novol, &novol_state, &[], &Inject::default())
                .0
        },
        Some(&novol),
        &novol_state,
    );
    for x in Stack::statuses(&novol_ids) {
        assert_eq!(x, "running", "the no-volume project was not stopped");
    }

    // Two volumes carrying P's pgdata labels.
    let dup = format!("{}_pgdata_dup", s.project);
    s.track_volume(&dup);
    docker_ok(&[
        "volume",
        "create",
        "--label",
        &format!("com.docker.compose.project={}", s.project),
        "--label",
        "com.docker.compose.volume=pgdata",
        &dup,
    ]);
    check(
        "ambiguous pgdata volume",
        &|| s.switch_back(&[], &Inject::default()).0,
        Some(&s.project),
        &s.state,
    );
    let _ = docker(&["volume", "rm", &dup]);

    // No recorded pin: stop.sh refuses with 4 and that is passed on.
    let empty_state = s.work.path().join("state-empty");
    std::fs::create_dir_all(&empty_state).unwrap();
    check(
        "no recorded pin (stop.sh exit 4)",
        &|| {
            s.switch_back_with(&s.project, &empty_state, &[], &Inject::default())
                .0
        },
        None,
        &empty_state,
    );
    assert!(
        !empty_state.join("switched-back").exists(),
        "nothing recorded in the pin-less state dir"
    );
}

/// d04 (req 5; self-test case `copy_failure_leaves_original`): a failing
/// copy or verify step exits 1 with the unchanged message, keeps the
/// incomplete archive, never writes the original and records nothing; a
/// clean run afterwards succeeds.
#[test]
#[ignore = "needs Docker"]
fn d04_copy_failure_leaves_original() {
    let s = Stack::new("d04");
    let r = s.stop_sh();
    assert_eq!(r.code, Some(0), "stop.sh on the stand-in\n{}", r.show());
    let m0 = Stack::manifest(&s.pgdata(), true);
    let unchanged = format!("database volume {} unchanged", s.pgdata());
    let step = Regex::new(&format!(
        r"(?m)^switch-back: step \S+ failed; {}(\b|$)",
        regex::escape(&unchanged)
    ))
    .unwrap();

    let fail1 = format!("{}_pgdata_fail1", s.project);
    let (r, hit) = s.switch_back(
        &["--archive", &fail1],
        &Inject {
            fail_nth_run_naming: Some((1, fail1.clone())),
        },
    );
    assert!(
        hit,
        "the wrapper must have failed the copy run (no docker run named {fail1})\n{}",
        r.show()
    );
    assert_eq!(r.code, Some(1), "copy failure: exit 1\n{}", r.show());
    assert!(
        step.is_match(&r.stderr),
        "copy failure message must be `switch-back: step <name> failed; {unchanged}`\n{}",
        r.show()
    );
    assert!(
        r.stderr.contains(&fail1),
        "the message names the incomplete archive\n{}",
        r.show()
    );
    assert!(!r.stdout.contains("switch-back: done"), "{}", r.show());
    assert_eq!(
        Stack::manifest(&s.pgdata(), true),
        m0,
        "the original volume must be untouched"
    );
    assert!(
        Stack::volume_exists(&fail1),
        "the incomplete archive is not removed"
    );
    assert_eq!(s.switched_back(), None, "nothing recorded after a failure");
    assert!(
        Stack::volume_exists(&s.pgdata()) && Stack::volume_exists(&s.waqueue()),
        "volumes kept"
    );
    assert_calls_safe(&s.calls(), &s.pgdata(), &fail1, false);

    // A failure in the step after the copy (verification), when it exists.
    let fail2 = format!("{}_pgdata_fail2", s.project);
    s.clear_calls();
    let (r, hit) = s.switch_back(
        &["--archive", &fail2],
        &Inject {
            fail_nth_run_naming: Some((2, fail2.clone())),
        },
    );
    let mut recorded = None;
    if hit {
        assert_eq!(r.code, Some(1), "verify failure: exit 1\n{}", r.show());
        assert!(
            step.is_match(&r.stderr),
            "verify failure message\n{}",
            r.show()
        );
        assert_eq!(
            s.switched_back(),
            None,
            "nothing recorded after a verify failure"
        );
        assert!(
            Stack::volume_exists(&fail2),
            "the incomplete archive is not removed"
        );
    } else {
        assert_eq!(
            r.code,
            Some(0),
            "with no second run on the archive the run must succeed\n{}",
            r.show()
        );
        recorded = Some(fail2.clone());
    }
    assert_eq!(
        Stack::manifest(&s.pgdata(), true),
        m0,
        "the original volume must be untouched"
    );

    // A clean run now succeeds and its archive matches the original.
    if recorded.is_none() {
        let ok = format!("{}_pgdata_ok", s.project);
        s.clear_calls();
        let (r, _) = s.switch_back(&["--archive", &ok], &Inject::default());
        assert_eq!(r.code, Some(0), "clean run after failures\n{}", r.show());
        let caps = done_re(&s.project)
            .captures(&r.stdout)
            .unwrap_or_else(|| panic!("{}", r.show()));
        assert_eq!(&caps[1], ok.as_str(), "the done line names --archive");
        assert_calls_safe(&s.calls(), &s.pgdata(), &ok, true);
        recorded = Some(ok);
    }
    let arch = recorded.unwrap();
    assert_eq!(
        s.switched_back(),
        Some(vec![arch.clone()]),
        "only the successful archive is recorded"
    );
    assert_eq!(
        Stack::manifest(&s.pgdata(), true),
        m0,
        "the original volume must be untouched"
    );
    assert!(
        Stack::manifest(&s.pgdata(), false) == Stack::manifest(&arch, false),
        "the successful archive is an exact copy"
    );
    let labels = Stack::labels(&arch);
    assert_eq!(labels.get("toolaah.switch-back.source"), Some(&s.pgdata()));
    assert!(
        labels
            .get("toolaah.switch-back.at")
            .is_some_and(|v| Regex::new(r"^\d{8}T\d{6}Z$").unwrap().is_match(v)),
        "at label is a UTC stamp: {labels:?}"
    );
    assert_eq!(s.read_marker(&arch), s.marker, "marker in the archive");
}
