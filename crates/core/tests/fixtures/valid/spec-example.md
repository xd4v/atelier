---
status: in-progress          # columns are defined per board
tags: [auth, backend]
assignee: david
repos: [github.com/org/api, github.com/org/web]   # zero, one or several; remote URLs, never local paths
branch: task/fix-auth
agent_sessions: [claude:abc123]
created: 2026-12-01
---

# Fix token refresh race

## Spec
Requirements and acceptance criteria.

## Work log
Summary written by an agent at sign-off (§9).

## Decisions
- 2026-12-02: chose X over Y because …

## Commands
Written by Atelier at sign-off (§8). Fixed structure.
- `cargo test` · ok · 41 passed
- `sqlx migrate run` · ok
