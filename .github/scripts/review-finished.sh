#!/usr/bin/env bash
# Posts one PR comment that @mentions the author once every AI reviewer is
# done with the head commit, so that a mail filter can drop the per-finding
# emails and keep this one. The `notify` job of ai-review.yml calls it.
#
# Reads GH_TOKEN, GITHUB_REPOSITORY, PR, HEAD_SHA, AUTHOR, EVENT (the
# pull_request action), STARTED (UTC time the review round began), REVIEWERS
# (comma-separated names), REVIEW_RESULT (result of the reviewer jobs) and
# RUN_URL. DRY_RUN=1 prints the comment instead of posting it.
set -euo pipefail
api="repos/$GITHUB_REPOSITORY"
codex="chatgpt-codex-connector[bot]"

# Codex runs outside this workflow, and only when a PR is opened or marked
# ready, not on every push. It keeps its state in one comment that it edits.
# The same login is in `allowed_bots` in ai-fix.yml.
codex_state() {
  gh api "$api/issues/$PR/comments" --paginate --jq ".[] | select(.user.login == \"$codex\") | .body" |
    sed -n 's/.*codex-review-state:v1 \({.*}\) -->.*/\1/p' | tail -1
}
deadline=$((SECONDS + ${CODEX_WAIT_SECONDS:-600}))
# Wait until Codex is done with this commit. Its comment can appear after
# the Claude reviewers finish, so on those two events its absence is not an
# answer yet.
expect_codex=false
[ "$EVENT" = "synchronize" ] || expect_codex=true
while :; do
  state=$(codex_state || true)
  read -r codex_sha codex_status < <(jq -r '.code_review | "\(.commit_sha // "-") \(.status // "-")"' <<<"${state:-null}" 2>/dev/null || echo "- -")
  if [ "$codex_sha" = "$HEAD_SHA" ]; then
    # Any state on this commit that is not in progress is final.
    case "$codex_status" in pending | queued | in_progress | running) ;; *) break ;; esac
  elif [ "$expect_codex" = false ]; then
    break
  fi
  [ "$SECONDS" -lt "$deadline" ] || break
  sleep 20
done

# One line of JSON per top-level bot comment of this round. A finding is an
# inline comment on the head commit; a reviewer with none posts one plain
# comment instead. Both start with "[<reviewer name>]".
comments=$(
  gh api "$api/pulls/$PR/comments" --paginate --jq \
    ".[] | select(.original_commit_id == \"$HEAD_SHA\" and .in_reply_to_id == null and .user.type == \"Bot\") | {login: .user.login, body, finding: true}"
  gh api "$api/issues/$PR/comments" --paginate --jq \
    ".[] | select(.created_at >= \"$STARTED\" and .user.type == \"Bot\") | {login: .user.login, body, finding: false}"
)
rows=$(jq -rs --arg reviewers "$REVIEWERS" '
  . as $comments
  | $reviewers | split(",")[] as $name
  | [$comments[] | select(.body | startswith("[\($name)]"))] as $own
  | "| \($name) | \(if $own == [] then "posted nothing" else ($own | map(select(.finding)) | length) end) |"' <<<"$comments")

if [ "$codex_sha" != "$HEAD_SHA" ]; then
  codex_row="did not review this commit"
elif [ "$codex_status" = "completed" ]; then
  codex_row=$(jq -s --arg codex "$codex" 'map(select(.finding and .login == $codex)) | length' <<<"$comments")
else
  codex_row="$codex_status"
fi

body="@$AUTHOR AI review finished on \`${HEAD_SHA:0:7}\`.

| Reviewer | Findings |
|---|---|
$rows
| Codex | $codex_row |"
if [ "$REVIEW_RESULT" != "success" ]; then
  body="$body

The Claude reviewer jobs ended with \`$REVIEW_RESULT\`: $RUN_URL"
fi

if [ "${DRY_RUN:-}" = "1" ]; then
  echo "$body"
else
  gh api -X POST "$api/issues/$PR/comments" -f body="$body" --jq '.html_url'
fi
