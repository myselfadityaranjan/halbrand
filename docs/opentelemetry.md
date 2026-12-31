# Traces of OpenTelemetry

Many programs can record what an agent does with [OpenTelemetry](https://opentelemetry.io), as **spans**. A span is one operation, such as a call of a tool, with its start, its end and the span above it. Halbrand reads spans as OTLP JSON, with one object in the file or one on each line. The collector of OpenTelemetry writes such files:

```yaml title="collector.yaml"
receivers:
  otlp:
    protocols:
      http:
exporters:
  file:
    path: traces/my-harness/my-model/task-1.jsonl
    create_directory: true
service:
  pipelines:
    traces:
      receivers: [otlp]
      exporters: [file]
```

This file ends in `.jsonl`, so import the folder with `--layout "{harness}/{agent}/{task}.jsonl"`.

We never tried this import on a file from a real run, from any program. If yours is refused or read wrongly, please [report it](https://github.com/myselfadityaranjan/halbrand/issues).

Three things decide whether your files can be used:

- **The path names the harness, the agent and the task.** A file has many names in it, but it does not say which of them are these. If the path leaves one out, the import stops and shows the names in the file.
- **Each task of each agent has a file of its own.** If a file has several runs, they count as repeats of one task, and the command warns.
- **The arguments of the calls are recorded.** Without them, a call of a shell does not say what the agent did, and the command asks you what the tool does. Arguments that were cut, hidden or stored elsewhere count as missing.

Programs do not agree yet on how a span says that it is a call of a tool, and the names still change. Halbrand knows the names of these programs, in these versions:

| Names read from | A tool call is a span with | Are the arguments of a call recorded? |
|---|---|---|
| the GenAI conventions 0.1.0 | `gen_ai.operation.name` = `execute_tool` | only if you ask for it, for example with `OTEL_INSTRUMENTATION_GENAI_CAPTURE_CONTENT=SPAN_ONLY` |
| Claude Code 2.1.349 | the name `claude_code.tool` | only with `OTEL_LOG_TOOL_DETAILS=1` |
| Codex 0.180.0 | `codex.tool.phase` = `dispatch` | never, so import its session files instead |
| Gemini CLI 0.74.1 | `gen_ai.operation.name` = `tool_call` | only with its setting `telemetry.traces`, and long ones are cut |
| OpenHands SDK 1.73.1, through Laminar | `lmnr.span.type` = `TOOL` | yes, but all tools of MCP servers are called `MCPToolAction` |
| OpenInference of 2026-12-28 | `openinference.span.kind` = `TOOL` | yes |
| OpenLLMetry 0.64.2 | the convention, or `traceloop.span.kind` = `tool` | yes |
| LangSmith 0.14.9 | the convention, or `langsmith.span.kind` = `tool` | yes, but they can only be read if they are JSON |
| AI SDK 7.1.23 | the convention, or the name `ai.toolCall` | yes |
| Pydantic AI 2.85.0 | the convention, or the name `running tool` | yes |
| Strands Agents 1.71.0 | the convention | yes |
| CrewAI 1.15.56 | the convention | yes |
| Google ADK 2.17.1 | the convention | not since version 2.13 |
| Copilot Chat of 2026-12-29 | the convention | only with its setting `captureContent`. Without it, commands are there but cut at 256 characters |
| Microsoft Agent Framework 1.29.0 | the convention | only with `ENABLE_SENSITIVE_DATA` |

"The convention" is the one in the first row. Other programs work too if they follow it. A file with spans but without a call that Halbrand knows is refused, with a list of what is in it.

Halbrand knows the tools of Claude Code, Codex and Gemini CLI in their own spans, and those of OpenHands if the path names the harness `openhands`. For all others, [say what the tools do](import.md#tools-that-halbrand-does-not-know). In the file with your rules, the section `[otel]` counts for every trace of OpenTelemetry.

## Rules for the files

- **Record the arguments.** Without them, a call of a shell says nothing about what the agent did. If most calls of a tool lack them, the import asks what the tool does. Arguments that were cut, hidden or stored elsewhere count as missing.
- **Name the harness, the agent and the task in the path.** The file does not say which of its names are those, so the import never takes them from there. If the path leaves one out, the import stops and shows what the file says, such as `gen_ai.agent.name`, `service.name` and the conversation.
- **Write each task of each agent into a file of its own**, best with one trace for each run. A file with several runs counts as repeats of the same task, and the import warns about it.
- **Let each run have ids of its own.** A file is refused if several of its runs have the same ids. The Python SDK takes them from the module `random`, so this happens if a program calls `random.seed(42)` when it starts. Then write each run into a file of its own, and number the files with `{run}` in the layout.
- A run can go over several files, because the collector can start a new file when one is full, if `rotation` is set. Give all of them the same names, for example with `--layout "{harness}/{agent}/{task}/*.jsonl"`, and they are read as one if each starts with `resourceSpans`, `resourceLogs` or `resourceMetrics`. Empty files among them are left out, and one that is packed or cannot be opened makes the run a failed one. Together they can hold as much as one file.
- The order of the calls is the order in which they started, whatever the order in the file. For calls that ran at the same time, this may not be the order in which the agent asked for them. The import says how many there are.
- Some clocks count only milliseconds. Calls that began in the same moment and took longer than that ran side by side, so they count in the order `read`, `search`, `edit`, `run`, `test` and `other`, and then in the order of their names. If one of them ended in that moment, another can have come after it, and the run is refused.
- The agent can call the tool `buy` of an MCP server by a longer name that ends with it, such as `mcp__shop__buy` or `shop.buy`. Only letters and digits are compared, so `admin_tools_list` is the tool `admin.tools.list`, and `get_user` is `getUser`. Some programs take out letters such as `ö` and `ß`, so `mcp__shop__gr__e` is the tool `größe`.
- Calls that never ran because their arguments were not valid are left out, and the import warns about them.
- When an agent of the OpenAI Agents SDK hands its work over to another one, this counts as a call of the tool `handoff`, which is sorted as `other`.
- The import warns about runs that may be incomplete although nothing speaks against them: a call has no end, or the span above the agent is missing, so that nothing shows whether it was a crew that started more agents.
- The import warns if the harnesses were traced by different libraries. A difference can then come from the tracing and not from the agents.
- The built-in rules for the tools of Claude Code, Codex and Gemini CLI hold for their own spans. Those of OpenHands hold if the path names the harness `openhands`. For other programs, name the tools in a [tools file](import.md#tools-that-halbrand-does-not-know). Its section `[otel]` holds for all traces of OpenTelemetry.
- Logs and metrics are skipped. The binary form of OTLP, the output of console exporters and span objects of JavaScript are refused.

## What is a run

The spans of a program can be lost, and one trace can hold several runs. So the import follows a few fixed rules, and does not guess what is more likely:

- **Each topmost agent is a run**, with everything below it. It is read also if spans above it are missing, unless one of the reasons below applies.
- **A span that only starts agents is one run together with them**, also if each of them names a conversation of its own. This is a span such as `invoke_workflow`, or an agent that has other agents right below it, but calls no tool and asks no model itself. Examples are a crew of CrewAI and a pipeline of Google ADK. A step that OpenInference marks as `CHAIN` or LangSmith as `chain` counts like this if agents stand in it, or if it is the first span of its trace and a question to a model stands in it. If a job is traced as such a step, it is one run as well. Give each of its runs a trace of its own then.
- **A trace without an agent is one run** if it holds a question to a model and calls of tools. This holds also for a service that another program asked. Calls alone belong to nobody, also with steps around them, because a gateway or a thread of an agent can have written them.
- **Each conversation is a run of its own in such a trace** if all of its questions and calls name one with the same attribute, such as `session.id`. Everything that names the same one is one run, also if it stands in several steps. A step marked as `CHAIN` or `chain` that stands around several conversations, but around no agent, is no run, but a job that started them.
- **Only the outermost call of a tool counts.** What happens inside it was not a step of the agent. An agent inside a call is a subagent, and so is one that another program ran for the agent. Their calls are left out. The same holds for a subagent of OpenHands, which has a trace of its own. The import says for each harness how many calls were left out. If one harness leaves more of the work to subagents than another, the two can look different although the agents did the same.
- **A graph of LangGraph is one run with all of its steps**, also with those of the graphs that its nodes start, whatever conversations these name. OpenInference marks a step as an agent if its name contains `agent`, but this makes it no agent of its own. A graph inside the call of a tool is a subagent. Several graphs below one job are a run each only if OpenInference marked a step in each of them.
- **A span is an agent as well if questions to a model, calls of tools and agents stand right below it**, because it does the work of one. The agents below it can be its subagents then.
- **A call beside an agent belongs to nobody.** So does what a server or a gateway of MCP recorded. Such calls are left out and counted. If all work in the trace names its conversation, this holds for each conversation on its own: what names another one than the agent can be a run without an agent.
- **An agent without a call is a failed run.** A trace, or a conversation in it, that has neither an agent nor the call of a tool is no run. The same holds for a part of it below a missing span. This can be a question that a gateway passed on, or a run that ended before its first call. The import says how many there are.

## What is refused

A run is used only if its spans show which calls its agent made. Otherwise it stays in the study as a run that cannot be read, and the import says why:

| The import says that | This happens if | What you can do |
|---|---|---|
| the span of its agent is missing or has no end | the program was stopped, for example by a time limit, or did not send its last spans | end the program so that all spans are sent, or write a span `invoke_agent` around the agent |
| spans are missing that can have stood in it | another span is missing, and what stands below it began while the run went on, or was written by another program | export all spans of the trace, also those that say nothing about an agent, such as HTTP requests |
| a span lost attributes, so nothing says whether it was a call, an agent or something else | a span had more attributes than the limit | raise `OTEL_SPAN_ATTRIBUTE_COUNT_LIMIT` |
| the span above several of its agents is missing | nothing shows whether they are one crew or several runs | export that span, or write a trace for each run |
| its agent can be only a part of a graph, a crew or a conversation | the span around it is missing, and it is a node of LangGraph or has a `graph.node.id`, or its own span says that it works for a crew or after another agent. A thread that lost the context of the trace writes a trace of its own | export all spans of the trace, and pass the context on to threads, so that the whole run stands in one trace. Or write a span `invoke_workflow` around it |
| it can be a subagent | it began below a missing span while something else in its trace went on | export all spans, or write a trace for each run |
| several steps of its trace made calls and none is marked as an agent | a job without an agent started several graphs or chains, or a service answered several requests in one trace | write a span `invoke_agent` around each run, or name its conversation |
| an agent or a graph in another agent made calls, but no call started it | an agent that works itself has another one right inside it, which can be a subagent or can have taken over. Google ADK writes this if an agent calls `transfer_to_agent` | start subagents in the call of a tool. Put agents that work together side by side below a span `invoke_workflow`, not inside one another |
| another program made calls for its agent, but no call or agent stands around them | the agent sent a request to a service, and the calls can be steps of the agent or of the service | write a span `execute_tool` around the request, or a span `invoke_agent` in the service |
| several programs recorded its calls, and their clocks can differ | the calls have more than one `service.name`, or were made for several requests, as those of a crew whose agents run as services of their own | record all calls of an agent in one program, for example with a span `execute_tool` around each request. If one instance of a service answered all requests, name it with `service.instance.id` |
| two calls began in the same moment and one ended in it | the clock was too coarse to show whether the other one came after it | record the times of spans more exactly |
| its spans name several conversations, but not all of them say which | only some spans of a job name their conversation | name it in all spans, with the same attribute |
| another run in the file names the same conversation | both went on at the same time, or by different clocks, so they can be parts of one workflow whose threads lost the context of the trace. Turns that come one after the other are runs of their own | keep the whole run in one trace, or write a file for each run |
| a call was recorded that can be one of its own | a server, a thread or somebody else recorded a call in any trace of the file while the run went on, or by another clock, and its span does not stand below the call of an agent | pass the context of the trace on, so that a call stands below its agent and what a server recorded below the call, or leave out the spans of MCP |
| two calls at the same time can be one that was recorded twice | two libraries traced the same tools, or a client of MCP recorded a call beside the agent and not inside its call | trace with only one library, or link the span of the client below the call |
| the operation of a call is not known | a span names a tool, but its operation is new | report it, please. Until Halbrand knows it, write such runs in [Halbrand's own format](import.md#a-format-you-can-write-yourself) |

- The attribute for the name of a conversation is `gen_ai.conversation.id`, and `session.id` and others are known as well. Set it on the first span of each run. It counts for all spans below, but not for those below a missing span.
- If the span above an agent is missing, nothing shows when the run began and ended. Then missing spans and calls of nobody count against it whenever they began. This does not hold if another program started the agent, which the `flags` of its span say.
- A workflow whose own span is missing looks like a job that started several runs. So several agents of one trace are refused then, also if each of them names a conversation of its own.
- Nothing in a file proves that a missing span was no call. An agent can call several tools at once, and it can call one before the model has ended its answer. So a run is refused also if the missing span can have been a step inside one of its calls.
- Only a link shows that a server and an agent recorded the same call. The same name at the same time does not, because the agent can have called the tool once more and lost that call.
- A graph of LangGraph is as good as an agent if the span above it is missing. It is known by several steps right below it. A single one can be all that is in a node.
- If something in a run went on after the span of its agent or its request had ended, nothing shows when the run was over. Then all that began later counts against it. If the agent is the first span of its trace, each missing span of the trace counts, because all of a trace stands below its first span.
- Two machines can have different clocks, and both can run the same program. So times are compared only between spans of one program, and within one request that it answered. What came from elsewhere counts against a run whenever it began. If a program names its instance with `service.instance.id` or `host.id`, all requests to that one have the same clock. Give each program a name of its own.
- A client of MCP can keep the context in which it was started, so its server records the calls of all later runs in the trace of the first one. So a call that a server recorded counts against each run of the file, unless its span stands below the call of an agent or of a subagent.
- Links from a span to others (`links`) are not read. Only its parent counts.
- Some losses leave no trace in a file, so the import cannot notice them. They stand in the [known issues](https://github.com/myselfadityaranjan/halbrand/blob/main/KNOWN_ISSUES.md#traces-of-opentelemetry).
