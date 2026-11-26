---
name: kitchen-cross-os-evidence
description: Use when saving or checking Linux and Windows run logs for a task (cross-OS gate, PR evidence). A task is done only with a passing run on both OSes.
---
# Cross-OS evidence
## Checklist (per task)
- [ ] Builds on Linux. Builds on Windows.
- [ ] The task's Verify command exits 0 on Linux.
- [ ] The same command exits 0 on Windows.
- [ ] Any failure was debugged on the OS where it failed.
- [ ] Both logs are in `evidence/<task>/` and linked in the PR.

## Log format (capture it from the real run; never hand-write or edit a log)
```
command: <exact command>
exit_code: 0
timestamp: 2026-11-27T10:00:00+05:30
os: Linux 6.x | Microsoft Windows NT 10.0...
---
<real output, not empty>
```
Files: `linux-<task>.log`, `windows-<task>.log`. Capture e.g. in PowerShell:
`$o = & <command> 2>&1 | Out-String; "command: <command>`nexit_code: $LASTEXITCODE`ntimestamp: $(Get-Date -Format o)`nos: $([Environment]::OSVersion)`n---`n$o" | Set-Content evidence\<task>\windows-<task>.log`
Linux/WSL/CI: same fields via `bash`.

## Reviewer fails it when
An OS is missing, `os:` does not match the file name, output is empty, the latest run did not exit 0, or the two OSes ran different commands.
