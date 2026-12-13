#!/usr/bin/env bash
# Dump PR/MR review context for coding agents: status, review threads, latest checks/pipelines.
# Ported and adapted from kulman-all-in-one/gui/scripts/mr-context.sh.
#
# Defaults to GitHub (`gh`), and supports GitLab (`glab`) via `--gitlab` or when
# `origin` points to GitLab.
#
# Usage:
#   scripts/mr-context.sh <pr-number | mr-iid | !iid | url>
#   scripts/mr-context.sh --gitlab <!iid | url>
#
# Rules when agents reply in review threads:
# - Reply in Russian and explicitly mark agent-authored messages
#   (e.g., end with "— подготовлено агентом").
# - Never merge PRs/MRs autonomously — humans only.
set -euo pipefail

mode="auto"
if [ "${1:-}" = "--gitlab" ]; then
  mode="gitlab"
  shift
elif [ "${1:-}" = "--github" ]; then
  mode="github"
  shift
fi

arg="${1:?usage: scripts/mr-context.sh [--github|--gitlab] <number | !iid | url>}"

if [ "$mode" = "auto" ]; then
  remote_url=$(git remote get-url origin 2>/dev/null || true)
  if [[ "$arg" == *"/merge_requests/"* ]] || [[ "$arg" == "!"* ]] || [[ "$remote_url" == *"gitlab"* ]]; then
    mode="gitlab"
  else
    mode="github"
  fi
fi

if [ "$mode" = "github" ]; then
  num="${arg##*/pull/}"
  num="${num#\#}"
  num="${num%%[^0-9]*}"
  [ -n "$num" ] || { echo "cannot parse PR number from: $arg" >&2; exit 1; }

  echo "=== GitHub PR #$num — status ==="
  gh pr view "$num" --json number,title,state,isDraft,mergeable,mergeStateStatus,headRefName,baseRefName,headRefOid,url \
    --template $'title:   {{.title}}{{if .isDraft}}  [DRAFT]{{end}}\nstate:   {{.state}}   mergeable: {{.mergeable}} ({{.mergeStateStatus}})\nbranch:  {{.headRefName}} -> {{.baseRefName}}   sha: {{.headRefOid}}\nurl:     {{.url}}\n'

  echo
  echo "=== Review comments ==="
  gh pr view "$num" --json reviews,comments --jq '
    ("--- reviews (" + (.reviews | length | tostring) + ") ---"),
    (.reviews[] | "  @\(.author.login) [\(.state)]: \(.body)"),
    "",
    ("--- issue comments (" + (.comments | length | tostring) + ") ---"),
    (.comments[] | "  @\(.author.login): \(.body)")
  '

  echo
  echo "=== Checks ==="
  gh pr checks "$num" || true
  exit 0
fi

# GitLab mode (`glab` + `jq`, compatible with kulman-all-in-one)
iid="${arg##*/merge_requests/}"
iid="${iid#!}"
iid="${iid%%[^0-9]*}"
[ -n "$iid" ] || { echo "cannot parse MR iid from: $arg" >&2; exit 1; }

BASE="projects/:id/merge_requests/$iid"
mr=$(glab api "$BASE")
head_sha=$(echo "$mr" | jq -r '.sha // .diff_refs.head_sha // empty')

echo "=== GitLab MR !$iid — status ==="
echo "$mr" | jq -r '
  "title:   \(.title)\(if .draft then "  [DRAFT]" else "" end)",
  "state:   \(.state)   merge_status: \(.detailed_merge_status // .merge_status)",
  "threads: blocking_discussions_resolved=\(.blocking_discussions_resolved)   conflicts: \(.has_conflicts)",
  "branch:  \(.source_branch) -> \(.target_branch)   sha: \(.sha)",
  "url:     \(.web_url)"
'

echo
echo "=== Review threads ==="
glab api --paginate "$BASE/discussions?per_page=100" | jq -rs 'add |
  def pos: (.position // {}) | "\(.new_path // "—")\(if .new_line then ":\(.new_line)" else "" end)";
  def notes: .notes[] | "  @\(.author.username):", (.body | split("\n") | map("    " + .) | join("\n"));
  def open: any(.notes[]; .resolvable == true and .resolved == false);
  def resolvable: any(.notes[]; .resolvable == true);
  [.[] | select(.notes[0].system != true)] as $ds
  | ($ds | map(select(open))) as $open
  | ($ds | map(select(resolvable | not))) as $plain
  | ($ds | map(select(resolvable and (open | not)))) as $done
  | "--- unresolved (\($open | length)) ---",
    ($open[] | "<<< \(.id) >>>  \(.notes[0] | pos)  @\(.notes[0].author.username)", notes, ""),
    "--- plain comments (\($plain | length)) ---",
    ($plain[] | "<<< \(.id) >>>  @\(.notes[0].author.username)", notes, ""),
    "--- resolved (\($done | length)) ---",
    ($done[] | "<<< \(.id) >>>  \(.notes[0] | pos)  @\(.notes[0].author.username)  \(.notes[0].body | gsub("\n"; " ") | .[0:160])")
'

echo
echo "=== Latest MR pipeline ==="
pipe=$(glab api "$BASE/pipelines?per_page=1")
if [ "$pipe" = "[]" ]; then
  echo "no pipelines"
else
  echo "$pipe" | jq -r --arg head "$head_sha" '.[0] |
    "#\(.id)  \(.status)  sha=\(.sha[0:8])  \(.web_url)" +
    (if ($head | length) == 0 then
       "\nWARNING: MR head sha unknown — stale-pipeline check skipped"
     elif .sha != $head then
       "\nSTALE: pipeline is for an older sha (head=\($head[0:8])) — a new pipeline/re-review is pending"
     else "" end)'
  pid=$(echo "$pipe" | jq -r '.[0].id')
  glab api --paginate "projects/:id/pipelines/$pid/jobs?per_page=100" | jq -rs 'add |
    map(select(.status != "success")) as $bad
    | if ($bad | length) == 0 then "all jobs green"
      else "non-green jobs:", ($bad[] | "  \(.status)\t#\(.id)\t\(.name)\t\(.web_url)"),
           "(log: glab api \"projects/:id/jobs/<job_id>/trace\" | tail -100)" end'
fi
