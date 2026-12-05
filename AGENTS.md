# Conduit agent rules

## Product priority

- Conduit exists because Link to Windows consumed too much CPU on the phone and caused lag, heat,
  and battery drain. Preserving low idle CPU, low wakeup frequency, low radio activity, and low
  background memory/thread/socket cost is the primary product constraint.
- Do not add periodic polling, recurring throughput tests, background benchmarks, keep-awake loops,
  or continuous scoring work merely to make routing or UX "smarter". Prefer event-driven callbacks,
  blocked I/O, bounded one-shot work, passive measurements from traffic that already exists, and
  work shifted to the plugged-in Windows side when possible.
- A feature that materially increases Android idle CPU/radio wakeups must justify that cost explicitly
  and should be rejected or redesigned when an event-driven alternative exists.

## Continuity / handoff

- Keep any local resume checkpoints or machine-specific notes strictly under `.local/` (never tracked or committed to this public repository).
- Never commit personal domains, Tailscale/LAN IPs, workstation hostnames, device serials, absolute local paths, passwords, API keys, tokens, or private keys into tracked files or docs.

## Git attribution

- Commits created by an agent must use `Codex <codex@openai.com>` as both author and committer.
- Do not rewrite historical commit authorship unless the user explicitly asks.
- Do not push unless the user explicitly requests it in the current context.
