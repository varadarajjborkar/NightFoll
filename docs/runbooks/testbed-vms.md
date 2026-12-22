# Test bed VMs (real end-to-end runs that never touch the user's desktop)

The macOS guest `nf-mac` runs the real `nightfoll-agent` and `nf-exec-mac` with the laptop models. Everything is headless: no window, no focus change, no sound on the host. Scripts are in `infra/testbed/`; progress and findings in the project notes.

## Safety rules

- Only Homebrew core or official sources. Host changes are listed in the progress file. No kexts, drivers, daemons or launch agents on the host. SIP is off INSIDE the guest only.
- One VM at a time, 4 GB RAM, 4 CPUs. `vmctl.sh start` refuses below 6 GB free plus inactive host RAM. Stop the VM when a batch ends (`vmctl.sh stop nf-mac` or ssh `sudo shutdown -h now`).
- NAT only. The guest reaches the laptop models 192.168.1.20:8080 and 8081. No user accounts, Keychain items or files enter the guest.
- Laptop models: use them only when `pgrep -fl "nightfoll-agent.*listen"` prints nothing and no other live regression is running (a second client makes the planner time out at 20 s).

## Day to day

```
infra/testbed/vmctl.sh start nf-mac          # headless, waits for ssh
infra/testbed/vmctl.sh ssh nf-mac 'uname -a' # key login as user lume
infra/testbed/run_task.sh nf-mac --task s1   # one smoke task: agent repl, evidence, check; prints PASS/FAIL
infra/testbed/run_task.sh nf-mac "open TextEdit" "type hello"   # ad hoc, result RAN
infra/testbed/vmctl.sh restart nf-mac        # ssh shutdown, wait, start (lume restart is broken)
infra/testbed/vmctl.sh stop nf-mac
```

Evidence per run: `~/nightfoll-data/testbed/runs/nf-mac/<timestamp>-<task>/` with `agent.log`, `requests.txt`, `before.png`, `after.png`, `state.json` (apps, windows, front AX tree), `check.txt`, `result.json`. Tasks live in `infra/testbed/tasks/mac.tsv` (`id<TAB>pre<TAB>check<TAB>utterances joined by |`), start-state scripts in `pre/mac/`, checks in `checks/mac/` (they run in the guest GUI session and exit 0 for PASS).

Binaries: `infra/testbed/install_agent.sh [agent] [exec]` copies the release builds from the main checkout into `~/nf/bin` in the guest, re-signs them ad hoc and installs `guest/config.mac.toml` (planner :8080, grounder :8081, executor path in the guest, phone off). Re-run it after every rebuild (the VM must be up).

## One-time setup (already done for nf-mac)

1. `lume pull macos-tahoe-vanilla:latest nf-mac --storage nfvm` (Lume storage `nfvm` is `~/nightfoll-data/vm`). `lume set nf-mac --cpu 4 --memory 4GB`.
2. `setup_mac_guest.sh 1` (host SSH key, passwordless sudo for `lume`, password), `rotate` (password `[a-z0-9]{24}` in Keychain `nightfoll-vm-mac`, read inline, never printed), `2` (auto-login through kcpassword so a GUI session exists headless, no sleep or lock), `3` (literal typing: no auto-capitalisation or completion).
3. SIP off inside the guest. The stock `lume sip off` fails on macOS 26.4 recovery (its menu automation opens "About Recovery" instead of Terminal), so it is done by hand over the recovery VNC with vncdotool (`~/nightfoll-data/vm/venv-vnc`, installed by the user, not on PATH):
   - VM stopped. `lume run nf-mac --recovery-mode true --detach --display none --vnc-port 5999 --vnc-password <temporary word>`.
   - With `vncdo -s 127.0.0.1::5999 -p <word>`: click Options (centre of the picker) and press Enter; Enter again at Language; click Utilities in the menu bar, then Terminal; type `csrutil disable`, `y`, user `lume` and the guest password (typed through the vncdotool Python API so it is not on a command line; use `keyPress` per character, `type` is not in the API).
   - `halt`, then `lume stop nf-mac` if needed. The recovery VNC listens on all interfaces for a few minutes with a password; do it on a trusted network.
   - Check after boot: `vmctl.sh ssh nf-mac csrutil status` says disabled.
4. `install_agent.sh`, then `setup_mac_guest_tcc.sh` (TCC rows for Accessibility, ScreenCapture, PostEvent, ListenEvent and AppleEvents to System Events, TextEdit, Safari, Notes and Finder, with the targets' code requirements from `csreq`; the system and user TCC.db; restarts tccd). Verify with `nightfoll-agent check` in the guest: "permissions: accessibility on, screen recording on".
5. `lume clone nf-mac nf-mac-base` once a clean state is wanted as the base for every batch.

## Known traps

- `timeout(1)` does not exist on macOS: `run_task.sh` uses a perl alarm wrapper.
- An AppleEvent to an app that is not running launches it. Do not script apps in pre or check steps unless needed.
- Notes scripting hangs or raises a consent dialog headless even with a TCC row: the Notes check reads its SQLite store instead.
- A pending consent dialog (or the System Settings window left from the image) takes focus from the app under test: the pre step closes System Settings; reboot the guest to clear a stuck dialog.
- `lume sip` also wants an admin password of lowercase letters, digits and hyphens only.

## Windows guest on the laptop

A Windows 11 Enterprise Evaluation guest under QEMU with WHPX, all in `C:\nightfoll-vm` on nightfoll-gpu. It uses one local account (`nf`, password in the Keychain item `nightfoll-vm-win`): never sign it into a Microsoft account or any service.

- Control from the Mac: `infra/testbed/win/vmctl-win.sh status | start | wait | ssh '<ps>' | scp <src> <dst> | shot <name> | stop`. The guest listens only on the laptop's 127.0.0.1 (ssh 22222, VNC 5901, monitor 4444).
- Without the Mac, on the laptop: `powershell -ExecutionPolicy Bypass -File C:\nightfoll-vm\nfvm.ps1 status` (or `stop`).
- Clean shutdown: `vmctl-win.sh ssh 'shutdown /s /t 0'`, then wait for `status` to say stopped (updates can take 15 minutes). `stop` cuts power after 60 s and `kill` at once.
- RAM: 3 GB guest, start needs 3.8 GB available. `watchdog.ps1` quits the guest when available RAM stays under 0.5 GB.
- Deploy: cross-build `nightfoll-agent.exe` and `nf-exec-win.exe` on the Mac (`x86_64-pc-windows-gnu`, release, target dir `~/nightfoll-data/cargo-target-testbed-win`), then `infra/testbed/win/install_win.sh`.
- Smoke tasks (`tasks/win.tsv`): one queue job for the batch, one guest boot, never with `laptop_lock.sh` inside:
  `laptop_jobs.py submit testbed-win "win smoke" 5 "$PWD" 45 -- infra/testbed/win/job_win.sh w1 w2 w3 w4 w5`. The job boots the guest, deploys, self-tests the desktop driver, runs the tasks and powers the guest off, also when it gives up. Evidence: `~/nightfoll-data/testbed/runs/nf-win/` (mem.log has the laptop RAM).
- A check passes only when it prints a PASS line itself and exits 0.
- Traps: the guest shell is PowerShell (there is no `true`); anything run in the desktop session needs `conhost --headless`, or its console takes the keystrokes.
- Base image: `C:\nightfoll-vm\nfwin-base.qcow2` (installed, ssh in, nothing deployed). Restore with the guest stopped: `copy /y nfwin-base.qcow2 nfwin.qcow2`.
- Reinstall: `make_unattend_iso.sh`, copy the disc to `iso\unattend.iso`, `vmctl-win.sh start install`, send `mon 'sendkey ret'` a few times, and delete the disc from both machines afterwards. If the OpenSSH capability stalls, put `nf-sshmsi.ps1` (as `fix.ps1`), Microsoft's Win32-OpenSSH MSI (`openssh.msi`) and `nf_key.pub` on a disc, `mon 'change cd1 <iso>'`, and start it elevated with `sendkeys.ps1`.
- Remove everything: stop the guest, delete `C:\nightfoll-vm`, `winget uninstall SoftwareFreedomConservancy.QEMU`.
