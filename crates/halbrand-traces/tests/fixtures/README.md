# Trace fixtures

Small runs that never happened, written by hand. None of the text comes from a real trace.

Each file follows the source code or the documentation of the harness that writes the format, as it was in December 2026:

| File | Written after |
|---|---|
| `mini_swe_agent_v1.json` | mini-swe-agent 1.17 (`trajectory_format` `mini-swe-agent-1`) |
| `mini_swe_agent_v2.json` | mini-swe-agent 3.1 (`trajectory_format` `mini-swe-agent-1.1`) |
| `openhands_rows.jsonl` | the `output.jsonl` of the OpenHands benchmarks |
| `openhands_events/` | the events of the OpenHands agent SDK, one file each |
| `swe_agent.traj` | SWE-agent 1.1 with function calling |
| `swe_agent_typed.traj` | SWE-agent with typed commands |
| `atif_v1.json`, `atif_v2.atif.jsonl` | Harbor 0.32 (ATIF 1.7 and RFC 0004), the same run of Claude Code in both |
| `swe_agent_harbor.json` | Harbor 0.32 with SWE-agent (ATIF 1.5), the same run as `swe_agent_typed.traj` |
| `terminus_2.json` | Harbor 0.32 with Terminus 2 |
| `claude_code.jsonl` | a session of Claude Code 2 |
| `codex.jsonl` | a rollout of Codex |
| `inspect.json` | a log of Inspect, written with `--log-format json` |
| `inspect_zstd.eval` | the same log as Inspect packs it, with a part for each sample |
