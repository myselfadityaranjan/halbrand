# Traces of OpenTelemetry

Many programs can record what an agent does with [OpenTelemetry](https://opentelemetry.io), as **spans**. A span is one operation, such as a call of a tool, with its start, its end and the span above it. This page says how to record spans that Halbrand can use, what counts as a run, and what to do if a run is refused.

Does your harness write another format from the [table of formats](import.md#formats)? Then import that one. Its files have the arguments of the calls, and spans often do not.

We never tried this import on the runs of a real agent. We wrote it from source code and documentation, and test it with small files made by hand. On 31 December 2026, we also tried it on spans that most of [these programs](#programs-that-halbrand-knows) wrote while a script answered in place of a model. We had none of Claude Code and Copilot Chat. This page says where we found a problem. If your file is refused or read wrongly, please [report it](https://github.com/myselfadityaranjan/halbrand/issues).

## Record the traces

### Choose a library

[Some programs](#programs-that-halbrand-knows) write spans themselves. For others, you need a library that does it. LangGraph and the OpenAI Agents SDK are two of these. Three families of libraries have a Python package for each of them:

| Family | For LangGraph and LangChain | For the OpenAI Agents SDK | What Halbrand cannot see |
|---|---|---|---|
| OpenTelemetry's own, 1.4b0 | `opentelemetry-instrumentation-genai-langchain` | `opentelemetry-instrumentation-genai-openai-agents` | The arguments, unless you [ask for them](#programs-that-halbrand-knows). Handoffs in the OpenAI Agents SDK |
| OpenInference, 0.1.94 and 2.9.4 | `openinference-instrumentation-langchain` | `openinference-instrumentation-openai-agents` | In LangGraph and LangChain, the arguments of a call that has only one, if this is a text |
| OpenLLMetry, 0.64.2 | `opentelemetry-instrumentation-langchain` | `opentelemetry-instrumentation-openai-agents` | In the OpenAI Agents SDK, handoffs and who made a call. The calls of a subagent count as calls of the agent |

- **Use the same family for all harnesses.** Otherwise, what a library leaves out looks like a difference between the harnesses.
- **Take OpenInference if your agents hand work over to each other**, and OpenTelemetry's own packages if they do not.
- **Look out for a shell that takes only the command.** With OpenInference, Halbrand cannot read this one argument in LangGraph, so it does not know what the commands did. OpenTelemetry's own packages record it if you [ask for it](#programs-that-halbrand-knows). If you need OpenInference, sort the shell [as `run`](import.md#tools-that-halbrand-does-not-know) for all harnesses. Otherwise they look different even if the agents do the same.
- **Trace CrewAI with OpenInference.** OpenLLMetry records only its calls to MCP servers. If a run has other calls too, they are missing, and nothing warns you.

The import warns if different libraries wrote the spans. This happens even within one family, because each harness has a package of its own. Then compare a file of each harness: do both have the arguments, the handoffs and the calls of subagents?

### Switch the library on

Your program has to switch the library on at its start. This does it for LangGraph and OpenInference:

<!-- not run: the libraries are not a part of Halbrand -->
```python
from openinference.instrumentation.langchain import LangChainInstrumentor
from opentelemetry import trace
from opentelemetry.exporter.otlp.proto.http.trace_exporter import OTLPSpanExporter
from opentelemetry.sdk.trace import TracerProvider
from opentelemetry.sdk.trace.export import BatchSpanProcessor

provider = TracerProvider()
provider.add_span_processor(BatchSpanProcessor(OTLPSpanExporter()))
trace.set_tracer_provider(provider)
LangChainInstrumentor().instrument(tracer_provider=provider)

...  # run your agent here

provider.shutdown()  # sends the last spans
```

This also needs the packages `opentelemetry-sdk` and `opentelemetry-exporter-otlp-proto-http`. With another library, change these parts:

- **OpenInference for the OpenAI Agents SDK:** take `OpenAIAgentsInstrumentor` from `openinference.instrumentation.openai_agents`.
- **OpenTelemetry's own packages:** take `LangChainInstrumentor` from `opentelemetry.instrumentation.genai.langchain`, or `OpenAIAgentsInstrumentor` from `opentelemetry.instrumentation.genai.openai_agents`.
- **OpenLLMetry:** install `traceloop-sdk`, and take `Traceloop` from `traceloop.sdk`. `Traceloop.init(app_name="my-agent", api_endpoint="http://localhost:4318")` makes the provider and switches the library on. Then `trace.get_tracer_provider()` is the provider to shut down.

We recorded spans in these ways, with the versions in the table above. For other programs, look into their documentation.

### Write the spans into files

Halbrand reads OTLP JSON, with one object in the file or one on each line. The [collector of OpenTelemetry](https://opentelemetry.io/docs/collector/), a program of its own, writes such a file with this configuration. Change its `path` for each task and each agent:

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

Start the collector before your program. We used its distribution `otelcol-contrib`, version 0.167.0:

<!-- not run: the collector is not a part of Halbrand -->
```sh
otelcol-contrib --config collector.yaml
```

It waits for spans at `http://localhost:4318`, where [the code above](#switch-the-library-on) sends them. Many programs that write spans themselves do the same if you set `OTEL_EXPORTER_OTLP_ENDPOINT=http://localhost:4318` and `OTEL_EXPORTER_OTLP_PROTOCOL=http/protobuf`.

The files end in `.jsonl`, so the import needs a layout:

<!-- not run: the traces come from your own program. tests/test_import_docs.py tries the layout -->
```sh
halbrand import traces --layout "{harness}/{agent}/{task}.jsonl" --out study.hb
```

Halbrand uses a run only if its spans show which calls the agent made. So take care of these points before you run all tasks:

- **Write a file for each task of each agent.** The path has to name the harness, the agent and the task, because the file does not say which of the names in it these are. If a file has several runs, they count as repeats of its task, and the import warns.
- **Give each run a trace of its own**, with the span of its agent around everything. If your program writes no such span, [add one](#add-a-span-of-your-own). If several runs without such a span share a trace, name the conversation of each run in `gen_ai.conversation.id`, on its first span.
- **Record the arguments of the calls.** Many programs do this only if a setting says so, as [the table below](#programs-that-halbrand-knows) shows. Without arguments, a call of a shell does not say what the agent did, and the import asks you what the tool does. Arguments that were cut, hidden or stored elsewhere count as missing.
- **Export all spans of a trace**, also those that say nothing about an agent, such as HTTP requests. Do not filter them or keep only a sample. Any missing span could have been a call.
- **Let the program end by itself.** A span is sent only after it has ended. If a time limit kills the program, the span of the agent is lost. So let the program stop the agent and then send its last spans, in Python with [`shutdown()`](#switch-the-library-on).
- **Record each call once.** Trace with one library only. If a server or a thread records calls too, pass the context of the trace on to it, so that its spans stand below the call of the agent. Otherwise leave its spans out.

If the collector starts a new file when one is full (`rotation`), give each task a folder. Write `path: traces/my-harness/my-model/task-1/spans.jsonl`, and import with `--layout "{harness}/{agent}/{task}/*.jsonl"`. The files in a folder are read as one if each starts with `resourceSpans`, `resourceLogs` or `resourceMetrics`. Together, they can be as large as [one file](import.md#formats). Empty files are left out. If one is packed or cannot be read, the run counts as failed.

### Add a span of your own

Do this if your program writes no span of the agent, or if [the reason for a refusal](#what-is-refused) asks for a span. In Python:

<!-- not run: the libraries are not a part of Halbrand. tests/test_import_docs.py tries the attribute -->
```python
from opentelemetry import trace

tracer = trace.get_tracer("my-program")
with tracer.start_as_current_span("my run", attributes={"gen_ai.operation.name": "invoke_agent"}):
    ...  # run your agent here
```

Halbrand looks at the attribute and not at the name of the span. These values say what the span is:

| `gen_ai.operation.name` | Write the span around |
|---|---|
| `invoke_agent` | one run of an agent |
| `invoke_workflow` | several agents that work together in one run |
| `execute_tool` | one call of a tool. It also needs the name of the tool, in `gen_ai.tool.name` |

If an error ends the run, let it leave the `with` block. Python then writes it into the span, and Halbrand sees [how the run ended](#how-a-run-ended). If your code catches the error inside, the run can count as complete, and nothing warns you.

### Try one file first

This Python code reads the file of one run and prints the calls of the agent:

<!-- not run: the file comes from your own program. tests/test_import_docs.py runs it on a file made by hand -->
```python
from pathlib import Path
from halbrand.adapters import read_trace

text = Path("traces/my-harness/my-model/task-1.jsonl").read_text()
actions = read_trace(text)
print(actions.tools)
```

It can also stop, for one of two reasons:

- **The run is refused.** Look for the reason [in this table](#what-is-refused).
- **Halbrand does not know what a tool does.** Then the message shows a list of tools below the line `["*"]`. Copy it with this line into a file `tools.toml`, [say what each tool does](import.md#tools-that-halbrand-does-not-know), and name the file:

<!-- not run: the file comes from your own program. tests/test_import_docs.py runs it on a file made by hand -->
```python
actions = read_trace(text, tools="tools.toml")
print(actions.tools)
```

This code does not know the name of your harness, so a section with that name does not count here. The section `["*"]` counts for every harness, and `[otel]` for every trace of OpenTelemetry. You can use the same file with `--tools` when you import.

## Programs that Halbrand knows

Programs do not agree yet on how a span says that it is a call of a tool, and the names still change. Halbrand knows the names of these programs, in these versions:

| Program or library | A tool call is a span with | Are the arguments of a call recorded? |
|---|---|---|
| the GenAI conventions 0.1.0 | `gen_ai.operation.name` = `execute_tool`, or `mcp.method.name` = `tools/call` | only if you ask for it, for example with `OTEL_INSTRUMENTATION_GENAI_CAPTURE_MESSAGE_CONTENT=SPAN_ONLY`. The conventions now call this variable `OTEL_INSTRUMENTATION_GENAI_CAPTURE_CONTENT` |
| Claude Code 2.1.349 | the name `claude_code.tool` | only with `OTEL_LOG_TOOL_DETAILS=1` |
| Codex 0.180.0 | `codex.tool.phase` = `dispatch` | never, and [its runs are refused](#codex-and-gemini-cli) |
| Gemini CLI 0.74.1 | `gen_ai.operation.name` = `tool_call` | only with its setting `telemetry.traces`, and long ones are cut. [Its runs are refused](#codex-and-gemini-cli) |
| OpenHands SDK 1.73.1, through Laminar | `lmnr.span.type` = `TOOL` | yes, but all tools of MCP servers are called `MCPToolAction` |
| OpenInference of 2026-12-28 | `openinference.span.kind` = `TOOL` | yes, with [one exception](#choose-a-library) |
| OpenLLMetry 0.64.2 | the convention, or `traceloop.span.kind` = `tool` | yes |
| LangSmith 0.14.9 | the convention, or `langsmith.span.kind` = `tool` | yes, but they can only be read if they are JSON |
| AI SDK 7.1.23 | the convention, or the name `ai.toolCall` | yes |
| Pydantic AI 2.85.0 | the convention, or the name `running tool` | yes |
| Strands Agents 1.71.0 | the convention | yes |
| CrewAI 1.15.56 | the convention | yes |
| Google ADK 2.17.1 | the convention | yes before version 2.13. Since then, only with `OTEL_INSTRUMENTATION_GENAI_CAPTURE_MESSAGE_CONTENT=SPAN_ONLY` |
| Copilot Chat of 2026-12-29 | the convention | only with its setting `captureContent`. Without it, commands are there but cut at 256 characters |
| Microsoft Agent Framework 1.29.0 | the convention | only with `ENABLE_SENSITIVE_DATA` |

"The convention" is the one in the first row. Other programs work too if they follow it.

Halbrand knows what the tools of Claude Code, Codex and Gemini CLI do in the spans that these programs write themselves. It knows those of OpenHands if the path names the harness `openhands`. For all others, [say what the tools do](import.md#tools-that-halbrand-does-not-know).

### Codex and Gemini CLI

Do not record these two with OpenTelemetry. They spread one run over several traces, and Halbrand cannot tell yet what belongs together. So it refuses the runs.

- **Codex:** import its [session files](import.md#formats). They also have the arguments.
- **Gemini CLI:** Halbrand does not read its session files. Run it with [Harbor](import.md#runs-made-with-harbor), or write [a format of your own](import.md#a-format-you-can-write-yourself).

## What counts as a run

- **Each topmost agent is a run**, with everything below it. A trace with several topmost agents has several runs.
- **Agents that work together are one run** if the span around them is marked as a workflow or an agent, and calls no tool and asks no model itself. Examples are [a span `invoke_workflow`](#add-a-span-of-your-own), a crew of CrewAI and a pipeline of Google ADK. An ordinary span around several agents does not join them.
- **A step of the kind `CHAIN` or `chain`**, as OpenInference and LangSmith write it, counts in the same way if agents stand in it, or if it is the first span of its trace. So if your whole job is such a step, its runs count as one. Then give each run a trace of its own. There is one exception: if no agent stands in the step, and all questions and calls in it name their conversation, each conversation is a run.
- **A graph of LangGraph is one run** with all of its steps, even if the name of a step contains `agent`.
- **A trace without an agent is one run** if it has a question to a model and the call of a tool. If all questions and calls name their conversation with the same attribute, each conversation is a run. Halbrand knows the attributes `gen_ai.conversation.id`, `session.id`, `conversation.id`, `thread.id` and `gcp.vertex.agent.session_id`. A name counts for all spans below it.
- **Calls alone are no run**, because a server or a gateway can have written them. Questions alone are no run either.

## Which calls count

- **Only the calls that the agent made itself.** What happens inside the call of a tool is left out, and so are the calls of subagents, as in every format. [One library](#choose-a-library) does not show which calls these are. The same holds for an agent that another program ran for this one, and for a subagent of OpenHands, which has a trace of its own.
- **Calls that belong to no agent are left out**, such as those that a server recorded without a link to the agent. If a run can have made one of them, [it is refused](#what-is-refused).
- **Calls that never ran** because their arguments were not valid are left out only if the spans say so, as those of Pydantic AI do. Most other programs record them like any other call, so there they count.
- **Handing work over to another agent** counts if it was recorded as a call. In the OpenAI Agents SDK, the tool is then called `handoff` and sorted as `other`. In LangGraph, it is a tool like any other, with a name such as `transfer_to_fixer`, and the import asks what it does. Sort it as `other` too, so that both harnesses count it in the same way. [Some libraries](#choose-a-library) and Microsoft Agent Framework do not record handoffs.
- **The order is the one in which the calls started.** Calls that ran at the same time may have been asked for in another order. If they also began in the same moment, they count in a fixed order.

The import says how many calls it left out, and how many ran at the same time. It also warns if a run may be incomplete although nothing speaks against it, and if your harnesses were traced by [different libraries](#choose-a-library).

Logs and metrics are skipped.

## How a run ended

Halbrand looks for [errors that the agent did not cause](import.md#runs-that-something-else-ended) in the span of the agent. The error is its `error.type`. If there is none and the status of the span is an error, it is the `exception.type` of its last exception. If a run has several agents, only the last ones count, after which no other agent started, and the spans around them. In a run without an agent, the topmost steps of the kind `CHAIN` or `chain` count like agents. Errors in other spans are not looked at.

A trace says how its run ended only if the operation of this span is `invoke_agent` or similar, and if it has no error that Halbrand does not know. All other runs count as complete, and the import warns. [With many programs](https://github.com/myselfadityaranjan/halbrand/blob/main/KNOWN_ISSUES.md#traces-of-opentelemetry), these include runs that an error of the model's service ended. So [look for them yourself](import.md#runs-that-something-else-ended).

## What is refused

Halbrand does not guess, because a run that lacks some of its calls looks like the work of another agent. A refused run stays in the study as a failed one. `check` leaves it out. `diff` counts it as not solved, unless you [add its result](import.md#add-scores-to-your-runs).

The import gives a reason for each refused run. Many start with "its spans do not show which tool calls the agent made" or "it has an unexpected structure". Look for the words after that in this table. `...` stands for a name or a number. If a row asks for a span such as `invoke_agent`, [add it like this](#add-a-span-of-your-own), because its name alone does not count. For Codex and Gemini CLI, [do this instead](#codex-and-gemini-cli):

| The import says | What happened | What to do |
|---|---|---|
| the run did not end by itself | An [error that the agent did not cause](#how-a-run-ended) ended it. The import adds the name of the error | Run the task again |
| the span of its agent is missing or has no end | The program was stopped, or did not send its last spans | Let the program [end by itself](#write-the-spans-into-files). If it writes no span of the agent, add a span `invoke_agent` around the run |
| spans are missing that can have stood in it | Another span was lost or filtered out while the run went on. It can have been a call | Export all spans of the trace |
| its agent can be only a part of a graph, a crew or a conversation | The span around the agent is missing. The program was stopped, the span was filtered out, or a thread lost the context of the trace | Export that span, and pass the context on to threads. If there is no such span, write a span `invoke_workflow` around the run |
| a span lost attributes | The span had more attributes than the limit, so it can have been a call | Raise `OTEL_SPAN_ATTRIBUTE_COUNT_LIMIT` |
| the span above several of its agents is missing | The agents can be one run or several | Export that span, or give each run a trace of its own |
| it began below a missing span while something else in its trace went on | The agent can be a subagent | Export all spans, or give each run a trace of its own |
| several steps of its trace made calls and none is marked as an agent | A job started several graphs or chains, a service answered several requests, or one run has several steps and no span of an agent | Write a span `invoke_agent` around each run, or name its conversation |
| its spans name several conversations, but not all of them say which | Some questions or calls belong to no conversation | Name the conversation of all of them, with the same attribute |
| another run in the file names the same conversation | Both went on at the same time, or nothing shows that they did not. They can be parts of one run | Keep the whole run in one trace. If they are two runs, write a file for each |
| an agent or a graph in another agent made calls, but no call started it | The inner agent can be a subagent, or it can have taken over the work. Google ADK writes this if an agent calls `transfer_to_agent` | Start subagents in the call of a tool. Put agents that work together side by side below a span `invoke_workflow` |
| another program made calls for its agent | The agent sent a request to another program, and nothing says which of the two chose the calls | Write a span `execute_tool` around the request, or a span `invoke_agent` in the other program |
| several programs recorded its calls, and their clocks can differ | The calls have more than one `service.name`, or a service made them for several requests | Record all calls of an agent in one program, for example with a span `execute_tool` around each request. If one instance of a service answered all requests, let it name itself in `service.instance.id` |
| two calls at the same time can be one that was recorded twice | Two libraries traced the same tools, or a client of MCP recorded a call beside the one of the agent | Trace with one library, or put the span of the client below the call |
| a call of '...' was recorded that can be one of its own | A server, a gateway or a thread recorded a call without a link to an agent. It can stand in any trace of the file | Pass the context of the trace on, so that the span stands below the call of the agent. Or leave out the spans of MCP servers |
| two calls began in the same moment and one ended in it | The clock was too coarse to show which one came first | Record the times of the spans more exactly |
| several of its runs have the same ids | The program calls `random.seed` with the same number each time, and OpenTelemetry for Python takes its ids from there | Write each run into a file of its own, and number the files with `{run}` in the layout |
| it holds no tool call of the agent itself | All calls belong to subagents, or to no agent. The program can have been stopped before it sent the span of its agent | Let the program [end by itself](#write-the-spans-into-files). If it writes no span of the agent, write a span `invoke_agent` around the run |
| none of its spans is the call of a tool in a form that Halbrand knows | The agent called no tool, or your program uses names that Halbrand does not know | If the agent did call tools, please [report](https://github.com/myselfadityaranjan/halbrand/issues) the names in the message |
| it records calls as '...', a form that Halbrand does not know | A span names a tool, but its operation is new | Please report it. Until Halbrand knows it, write such runs in [our own format](import.md#a-format-you-can-write-yourself) |
| the span of a tool call has no ... | The name of the tool or the start of the call is missing | Record both. The name belongs into `gen_ai.tool.name` |
| a '...' does not have ... hexadecimal digits | The ids are not written in the way of OTLP JSON | Let the collector write the file |
| an OpenTelemetry file without spans cannot be read | The file has only logs or metrics | Export the traces |
| the output of a console exporter | It is not OTLP JSON | Let the collector write the file |
| OTLP in its binary form | It is not OTLP JSON | Let the collector write the file |

Three more things can help you to find the cause:

- **Halbrand compares times only within one program**, because two machines can have different clocks. If another program lost a span or recorded a call without a link, this counts against a run whenever it happened. Give each program a `service.name` of its own.
- **Only the span above counts.** Links between spans (`links`) are not read.
- **Some losses leave no sign**, so Halbrand cannot refuse these runs. The [known issues](https://github.com/myselfadityaranjan/halbrand/blob/main/KNOWN_ISSUES.md#traces-of-opentelemetry) list them.
