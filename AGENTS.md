# Agent Instructions

## Context stores

- Project knowledge: repo-local `ai/` (tracked in this repository).
- Private agent state (`brief.md`, `journal.md`): central context repo
  `projects/github.com/nijaru/kero/ai/` only; never in this repository.
- Do not move files between the two stores or re-merge them without explicit
  user direction. This project overrides the global "local `ai/` is legacy"
  rule.
