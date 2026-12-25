# GPU runner setup

For the owner. It lets GitHub measure frame timings on the RTX 5080 desktop
after each merge to `main`, and on a PR that gets the `gpu-check` label
(`.github/workflows/gpu.yml`). Until it is set up, no GPU job is queued.

## Decide first: is it worth it?

**Not on a PC you use yourself, while this repository is public.** GitHub
advises against self-hosted runners for public repositories. The checks in
`gpu.yml` protect that one workflow only: anyone may open a pull request that
brings a workflow of its own and asks for this runner, and so may anyone who
can push a branch. The settings below stop a stranger's workflow until you
approve it, but one approval by mistake runs their code on your PC.

What to do instead:

- **Measure by hand (recommended).** `cargo xtask bench --check` works on the
  desktop, and an agent with access to it can run it for a PR. You lose only
  the automatic run after a merge.
- **Make the repository private.** Then only people you invite can open pull
  requests, and the steps below are reasonable.
- **Use a PC with nothing of yours on it.** The baseline then has to be
  measured there.

## 1. Close the door to strangers

On GitHub: **Settings ▸ Actions ▸ General ▸ Approval for running fork pull
request workflows from contributors ▸ Require approval for all external
contributors**. Save.

From then on, read the changes under `.github/` before you approve a run for
a pull request from a fork. If in doubt, do not approve.

## 2. A Windows account of its own

A separate account keeps a job away from your files, browser and passwords.
In an administrator PowerShell:

```powershell
$password = Read-Host -AsSecureString 'Password for gpu-runner'
New-LocalUser gpu-runner -Password $password -PasswordNeverExpires
Add-LocalGroupMember -SID S-1-5-32-545 -Member gpu-runner   # Users, not Administrators
New-Item -ItemType Directory C:\actions-runner
icacls C:\actions-runner /grant 'gpu-runner:(OI)(CI)M'
```

That account can still read what every user of the PC can, for example
folders in the root of a second drive. Check yours: `icacls E:\`.

## 3. Tools

Installed for all users and on the `PATH`: Git, PowerShell 7, CMake, Ninja,
Python 3, Visual Studio Build Tools with the C++ workload, and the Vulkan SDK
(the smoke test uses its validation layer). Rust belongs to an account, so open a terminal as the new one and run
[rustup](https://rustup.rs) there:

```powershell
runas /user:gpu-runner powershell
```

## 4. Register the runner

On GitHub: **Settings ▸ Actions ▸ Runners ▸ New self-hosted runner ▸
Windows**. Run the commands it shows in the `gpu-runner` terminal, in
`C:\actions-runner`. When it asks:

- **additional labels:** `gpu-5080`
- **run as service:** no. A service has no desktop, and the smoke test opens
  windows.

Then on GitHub: **Settings ▸ Secrets and variables ▸ Actions ▸ Variables ▸
New repository variable**, name `GPU_RUNNER`, value `true`.

## 5. Use it

Start the runner in the `gpu-runner` terminal when the PC is free, and close
the window (or press Ctrl+C) before you play:

```powershell
cd C:\actions-runner; .\run.cmd
```

- While it is off, jobs wait for it, for at most 24 hours. Set `GPU_RUNNER`
  to `false` when it stays off for longer, or they pile up and fail.
- With a game running the job fails and says so: such timings mean nothing.
- `gpu-check` measures the commit it was added to. A new commit takes the
  label off again, except while the PR has a merge conflict.

## 6. Pin the driver

The baseline (`benchmarks/baseline-5080.json`) counts for one driver version
only, and the job fails when the driver is another. In the NVIDIA app, turn
off automatic driver updates. After an update you want, make a new baseline
with the PC idle, and commit it in a PR of its own:

```powershell
cargo xtask bench --bless
```

A PR that is meant to change the timings does the same. Without access to the
desktop, take `report.json` from the job's `bench` artifact and commit it as
the baseline.

## Remove it

Set `GPU_RUNNER` to `false`, remove the runner under **Settings ▸ Actions ▸
Runners**, then delete `C:\actions-runner` and the account
(`Remove-LocalUser gpu-runner`).
