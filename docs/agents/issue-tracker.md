# Issue tracker: Linear

Tasks, bugs and their order live in Linear, team `CRU`. Specs and PRs live in this
repo (`nstoilov99/crusty-engine`). How milestones, tasks and blockers fit together
is in `docs/roadmap/ROADMAP.md` ▸ **Order of work and blockers**.

## Conventions

On the agent server two scripts reach Linear. Elsewhere use the Linear tools your
harness has. If you have none, say so and leave the change to the owner.

- **What can start, and what waits**: `~/agent-board/ready.sh`, or `ready.sh M15`
  for one milestone.
- **Anything else**: `~/agent-board/lq.sh '<GraphQL>' '<variables as JSON>'`.
  Read an issue: `lq.sh 'query{issue(id:"CRU-97"){title description state{name}
  comments{nodes{body}}}}'`.
- **New issues go to Backlog, without the `agent` label.** An issue in Todo with
  that label is picked up by an unattended agent within minutes; only do that when
  the owner asks.
- **Blockers** are "blocks" relations, not sentences in the description. A blocker
  is open until its issue is completed, canceled or a duplicate. `ready.sh` counts
  the same way.
- **Close** an issue through a PR: `docs/roadmap/ROADMAP.md` ▸ **Merge policy and
  PR evidence**, item 7.

## Where specs actually live

The spec of a roadmap task is its section in `docs/roadmap/ROADMAP.md` (goal,
scope, acceptance) plus the plan in the PR description; its Linear issue points
there. A bug's spec is its Linear issue. The `/code-review` Spec axis reads those.
Ticket-sized breakdowns written during a task go in `.scratch/` (gitignored).

## Pull requests as a triage surface

**PRs as a request surface: no.** All PRs are the owner's own task branches.

## When a skill says "publish to the issue tracker"

Create a Linear issue, in the milestone's project if it belongs to one.

## When a skill says "fetch the relevant ticket"

Read the Linear issue with its comments; if the work has no issue, read the task's
section in the roadmap.
