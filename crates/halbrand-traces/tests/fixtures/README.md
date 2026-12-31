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
| `otel_convention.json` | the GenAI conventions of OpenTelemetry 0.1.0, with a subagent and a call over MCP |
| `otel_claude_code.jsonl` | spans of Claude Code 2.1.349, with lines in the wrong order |
| `otel_codex.jsonl` | spans of Codex 0.180.0, which have no arguments |
| `otel_crew.jsonl` | a crew of CrewAI as OpenInference writes it, at the top of its trace, below another span, and without its first span |
| `otel_gemini_cli.jsonl` | spans of Gemini CLI 0.74.1, with calls at the same time |
| `otel_langgraph.jsonl` | a graph of LangGraph as OpenInference writes it, in the same three places, with a tool that starts another graph |
| `otel_mcp.jsonl` | calls over MCP as CrewAI 1.15.56 and OpenLLMetry 0.64.2 write them, each with and without the span of the server |
| `otel_openai_agents.json` | spans of the OpenAI Agents SDK as OpenInference writes them, with a handoff and an agent as a tool |
| `otel_openhands.jsonl` | spans of the OpenHands SDK 1.73.1, sent through Laminar, with a subagent that has a trace of its own |
| `otel_openinference.json` | spans of OpenInference, with hidden arguments |
| `otel_openllmetry.json` | spans of OpenLLMetry 0.64.2 |
| `otel_pipelines.jsonl` | agents around other agents: a crew of CrewAI as OpenLLMetry 0.64.2 writes it, and a pipeline of Google ADK 2.17.1 |
| `otel_pydantic_ai.jsonl` | spans of Pydantic AI 2.85.0, with a call that never ran |
| `otel_several.jsonl` | one run each of AI SDK 7.1.23, LangSmith 0.14.9, Strands Agents 1.71.0, Google ADK 2.17.1, CrewAI 1.15.56 and Copilot Chat |
