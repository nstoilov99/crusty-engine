---
name: roadmap-task
description: Claim, plan, implement and close out a roadmap task (M11.2, M13.1, …) or expand a milestone outline in this engine. There is no plan file per task — the plan goes in the PR description — and the close-out touches a fixed set of files. Use when asked to start, plan, continue or close out a task or milestone.
---

A roadmap task runs claim → plan → packages → close-out. Goals, scope and gates
live in `docs/roadmap/ROADMAP.md`; tasks, their order and what blocks them live in
Linear. Do not create a file per task.

## 1. Orient and claim

1. Read `docs/roadmap/ROADMAP.md`: **How work runs**, then the task's
   section. Read the deferred ledgers it touches in
   `docs/roadmap/COMPLETED.md`.
2. Check the task is allowed to start (`ROADMAP.md` ▸ **Order of work and
   blockers**):
   - Its Linear issue has no open blocker. For a milestone that is still an
     outline, that is its planning issue: do not expand it while it is blocked. On
     the agent server: `~/agent-board/ready.sh M<NN>`. Elsewhere use the Linear
     tools you have. If you cannot reach Linear, stop and ask the owner; do not
     assume it is free.
   - A blocker is open: do the blocker first, or ask the owner. Do not start
     around it.
   - Its milestone may run beside whatever is already claimed (**What may run at
     the same time**).
   - Read the bugs in the milestone's project that touch the same code. Fix them
     with the task or say in the plan why not.
3. Read the subsystem sections of `docs/ARCHITECTURE.md` and the matching
   *Gotchas* section of `docs/KNOWLEDGE.md`; skim `CONTEXT.md` for the terms.
4. Verify every claim you will build on against the code. The roadmap records
   what was true when it was written.
5. Claim the milestone: check the open PRs for its id, then open your PR as a
   draft titled `M<NN>: <task>` before coding. In that PR, write its link in
   the status board's **Claimed** column and name any hot-path PR you will
   need.

**If the milestone is still an outline** (M15 and later), expand it first, in
`ROADMAP.md`, to the level of M11–M14: tasks with goal, scope, out of scope,
dependencies, acceptance and how to verify. Open that as a docs-only PR, run
the `council` skill on it, and merge it before any code PR. The milestone's
planning issue in Linear lists what else to do: decide on every open issue in the
project, search the other issues for work that has to come first, and create one
issue per task with its blockers. Close the planning issue by hand once all that
is done, not through the PR. You may tighten a gate; loosening or replacing
one needs the owner's approval in that PR.

Done when you can name the files you will change and the tests that cover
them.

## 2. Plan

Write the plan in the PR description (open the PR as a draft early):

1. **Goal** and **Out of scope**, from the roadmap section.
2. **What exists** — file and type names you verified.
3. **Design** — numbered decisions, each with the alternative rejected and
   why.
4. **Packages** — one reviewable commit each; each compiles and passes
   alone; name the tests each adds.
5. **Acceptance checklist** — the roadmap's acceptance items, each to be
   ticked with its proof.
6. **Questions for the owner** — only choices that change the work
   materially. Stop and ask; do not start packages on open questions.

Ask for a read-only challenge of the plan (see *Picking the right model for
workflows and subagents* in `CLAUDE.md`) and fold the findings in before
coding.

## 3. Packages

- Branch `m<NN>-<task>-<slug>` from `main` (for example `m11-2-headless`).
  One commit per package, conventional-commit subject, no trailers.
- Stay inside your track's paths. A change to a hot path (`Cargo.lock`, the
  ECS API, `FramePacket`, unowned paths) or to another track's paths goes in
  its own small PR that merges first.
- Per package: tests first where a seam exists (`/tdd`), then
  `bash scripts/ci_local.sh --quick` (or `pwsh scripts/ci_local.ps1 -Quick`)
  before the commit.
- Visual, editor or server changes: run the harness for that kind of change
  (`cargo xtask verify`, `cargo xtask server-gate`, once they exist) and keep
  the output for the PR.
- Working notes and recordings go in `.scratch/<task>/` (gitignored).

Done when every package is committed and the head commit is green on Linux and
on Windows, the way `ROADMAP.md` ▸ **Merge policy and PR evidence** asks: the
full local gate on both, or CI for a big change.

## 4. Close-out — every file, every time

| File | Change |
|---|---|
| `docs/roadmap/ROADMAP.md` | Your milestone's status-board row and section only: mark the task done with the PR number and move its section out in this same PR (nothing is left for after the merge), update **Open follow-ups** if the task closed or created one that waits for an occasion instead of a milestone |
| `docs/roadmap/COMPLETED.md` | Append the task section under its milestone's heading (so parallel tracks merge cleanly): status line with date, decisions, acceptance table (verified live / proven by tests / **not run**), review notes, **Deferred ledger** |
| `docs/ARCHITECTURE.md` | New or changed subsystem section |
| `docs/KNOWLEDGE.md` | `## <Area> Gotchas (<task id>)` — what the next agent would otherwise rediscover |
| `CONTEXT.md` | New canonical terms |

`CLAUDE.md` is not touched: Linear is the only record of what is next.

In Linear: name the issue in the PR description as `ROADMAP.md` ▸ **Merge policy
and PR evidence**, item 7, asks. If this is the milestone's last task, name its
close-out issue too: the next milestones wait for it. Deferred work that belongs
to a milestone becomes an issue in that milestone's project, and a blocker if it
has to be done before the milestone starts.

Then run `/code-review` against `main`, complete the PR evidence and follow
the merge rules, both in `ROADMAP.md` ▸ **Merge policy and PR evidence**.
