#!/usr/bin/env bash
# Decides whether the Claude jobs of an AI workflow run. The preflight job of
# ai-review.yml and ai-fix.yml calls it:
#
#   claude-app-probe.sh <label for notices> [--allow-workflow-token]
#
# Reads HAS_TOKEN ("true" when CLAUDE_CODE_OAUTH_TOKEN is set) and writes
# `enabled` and `use_workflow_token` to $GITHUB_OUTPUT.
#
# The action fails when the Claude GitHub App is not installed, and the
# workflow token cannot ask GitHub whether it is. So this asks for the app
# token the way the action does. Only a clear "not installed" answer skips;
# anything else leaves the jobs enabled, so a real failure still shows as a
# failed check.
label=$1
allow_workflow_token=${2:-}
enabled=true
use_workflow_token=false

if [ "$HAS_TOKEN" != "true" ]; then
  enabled=false
  echo "::notice::CLAUDE_CODE_OAUTH_TOKEN not set; $label skipped (see docs/ai-review-setup.md)"
else
  oidc=$(curl -sS --max-time 20 -H "Authorization: Bearer $ACTIONS_ID_TOKEN_REQUEST_TOKEN" \
    "$ACTIONS_ID_TOKEN_REQUEST_URL&audience=claude-code-github-action" | jq -r '.value // empty' || true)
  if [ -z "$oidc" ]; then
    echo "::notice::Claude app check inconclusive (no OIDC token); running $label"
  else
    echo "::add-mask::$oidc"
    body=$(mktemp)
    status=$(curl -sS --max-time 20 -o "$body" -w '%{http_code}' -X POST \
      -H "Authorization: Bearer $oidc" \
      https://api.anthropic.com/api/github/github-app-token-exchange || true)
    # On 200 the app is installed. The token in the answer is never read, and
    # it expires within the hour.
    message=$(jq -r '.error.message // .message // empty' "$body" 2>/dev/null || true)
    rm -f "$body"
    if [ "$status" = "401" ] && grep -qi 'not installed' <<<"$message"; then
      enabled=false
      echo "::notice::Claude GitHub App not installed; $label skipped (see docs/ai-review-setup.md)"
    elif [ "$status" = "401" ] && [ "$allow_workflow_token" = "--allow-workflow-token" ] &&
      grep -qi 'workflow validation failed' <<<"$message"; then
      # The app gives no token to a PR that changes the calling workflow.
      # The caller then uses the workflow's own token: comments come from
      # github-actions[bot], and they do not start ai-fix.yml.
      use_workflow_token=true
      echo "::notice::This PR changes the workflow; running $label with the workflow token (see docs/ai-review-setup.md)"
    elif [ "$status" != "200" ]; then
      echo "::notice::Claude app check inconclusive (HTTP $status); running $label"
    fi
  fi
fi

echo "enabled=$enabled" >> "$GITHUB_OUTPUT"
echo "use_workflow_token=$use_workflow_token" >> "$GITHUB_OUTPUT"
