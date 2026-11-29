#!/usr/bin/env bash
# Posts one PR comment that @mentions the author once every AI reviewer is
# done with the head commit, so that a mail filter can drop the per-finding
# emails and keep this one. The `notify` job of ai-review.yml calls it.
#
# Reads GH_TOKEN, GITHUB_REPOSITORY, PR, HEAD_SHA, AUTHOR, STARTED (UTC time
# the review round began), REVIEW_RESULT (result of the reviewer jobs) and
# RUN_URL. DRY_RUN=1 prints the comment instead of posting it.
set -euo pipefail
api="repos/$GITHUB_REPOSITORY"
codex="chatgpt-codex-connector[bot]"

# Codex runs outside this workflow, and only when a PR is opened or marked
# ready, not on every push. It keeps its state in one comment that it edits.
codex_state() {
  gh api "$api/issues/$PR/comments" --paginate --jq ".[] | select(.user.login == \"$codex\") | .body" |
    sed -n 's/.*codex-review-state:v1 \({.*}\) -->.*/\1/p' | tail -1
}
deadline=$((SECONDS + ${CODEX_WAIT_SECONDS:-600}))
while :; do
  state=$(codex_state || true)
  read -r codex_sha codex_status < <(jq -r '.code_review | "\(.commit_sha // "-") \(.status // "-")"' <<<"${state:-null}")
  [ "$codex_sha" = "$HEAD_SHA" ] && [ "$codex_status" = "running" ] && [ "$SECONDS" -lt "$deadline" ] || break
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
rows=$(jq -rs '
  map(select(.body | test("^\\[[^\\]]+\\]")) | .name = (.body | capture("^\\[(?<name>[^\\]]+)\\]").name))
  | group_by(.name)[] | "| \(.[0].name) | \(map(select(.finding)) | length) |"' <<<"$comments")

if [ "$codex_sha" != "$HEAD_SHA" ]; then
  codex_row="did not review this commit"
elif [ "$codex_status" = "completed" ]; then
  codex_row=$(jq -s --arg codex "$codex" 'map(select(.finding and .login == $codex)) | length' <<<"$comments")
else
  codex_row="still $codex_status"
fi

body="@$AUTHOR AI review finished on \`${HEAD_SHA:0:7}\`.

| Reviewer | Findings |
|---|---|
${rows:+$rows
}| Codex | $codex_row |"
if [ "$REVIEW_RESULT" != "success" ]; then
  body="$body

The Claude reviewer jobs ended with \`$REVIEW_RESULT\`: $RUN_URL"
elif [ -z "$rows" ]; then
  body="$body

The Claude reviewers posted nothing: $RUN_URL"
fi

if [ "${DRY_RUN:-}" = "1" ]; then
  echo "$body"
else
  gh api -X POST "$api/issues/$PR/comments" -f body="$body" --jq '.html_url'
fi
