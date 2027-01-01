//! The names that tools give to their spans and attributes, each with the version it was read from.
//!
//! These names still change. A new one belongs into this table and nowhere else.

const CONVENTION: &str = "the GenAI conventions 0.1.0";
const CLAUDE_CODE: &str = "Claude Code 2.1.349";
const CODEX: &str = "Codex 0.180.0";
const GEMINI: &str = "Gemini CLI 0.74.1";
const OPENHANDS: &str = "OpenHands SDK 1.73.1";
const PYDANTIC: &str = "Pydantic AI 2.85.0";
const OPENLLMETRY: &str = "OpenLLMetry 0.64.2";
const OPENINFERENCE: &str = "OpenInference of 2026-12-28";
const LANGSMITH: &str = "LangSmith 0.18.5";
const AI_SDK: &str = "AI SDK 7.1.23";
const STRANDS: &str = "Strands Agents 1.72.0";
const GOOGLE: &str = "Google ADK 2.17.1";
const CREWAI: &str = "CrewAI 1.15.56";
const COPILOT: &str = "Copilot Chat of 2026-12-29";
const MICROSOFT: &str = "Microsoft Agent Framework 1.29.0";
const AUTOGEN: &str = "AutoGen 0.7.5";

/// A name, and what it was read from.
pub(super) type Name = (&'static str, &'static str);
/// An event of a span, the attribute of it that matters, and what they were read from.
pub(super) type InEvent = (&'static str, &'static str, &'static str);

/// Something that only spans of one kind have.
#[derive(Clone, Copy)]
pub(super) enum Sign {
    /// The value of `gen_ai.operation.name`.
    Operation(&'static str),
    /// The start of such a value.
    OperationStart(&'static str),
    /// An attribute and its value.
    Attribute(&'static str, &'static str),
    /// An attribute and the start of its value.
    AttributeStart(&'static str, &'static str),
    /// The name of the span.
    Span(&'static str),
    /// The start of such a name.
    SpanStart(&'static str),
    /// The end of such a name.
    SpanEnd(&'static str),
}

/// How to know the call of a tool. The first row that fits counts.
pub(super) struct ToolCall {
    pub sign: Sign,
    pub read_from: &'static str,
    /// The harness whose tools these are, as Halbrand names it, or this format.
    pub tools: &'static str,
    /// Whether the span has the name of the tool.
    pub is_named_after_tool: bool,
}

/// The section of a tools file that holds for all spans, after that of the harness.
pub(super) const ANY_TOOLS: &str = "otel";

pub(super) const TOOL_CALLS: &[ToolCall] = &[
    ToolCall {
        tools: "gemini-cli",
        ..tool_call(Sign::Operation("tool_call"), GEMINI)
    },
    ToolCall {
        tools: "claude-code",
        ..tool_call(Sign::Span("claude_code.tool"), CLAUDE_CODE)
    },
    ToolCall {
        tools: "codex",
        is_named_after_tool: true,
        ..tool_call(Sign::Attribute("codex.tool.phase", "dispatch"), CODEX)
    },
    tool_call(Sign::Operation("execute_tool"), CONVENTION),
    tool_call(
        Sign::Attribute("openinference.span.kind", "TOOL"),
        OPENINFERENCE,
    ),
    tool_call(Sign::Attribute("traceloop.span.kind", "tool"), OPENLLMETRY),
    ToolCall {
        is_named_after_tool: true,
        ..tool_call(Sign::Attribute("lmnr.span.type", "TOOL"), OPENHANDS)
    },
    tool_call(Sign::Attribute("langsmith.span.kind", "tool"), LANGSMITH),
    tool_call(Sign::Span("ai.toolCall"), AI_SDK),
    tool_call(Sign::Operation("handoff"), OPENLLMETRY),
    tool_call(MCP_CALL.0, CONVENTION),
];

const fn tool_call(sign: Sign, read_from: &'static str) -> ToolCall {
    ToolCall {
        sign,
        read_from,
        tools: ANY_TOOLS,
        is_named_after_tool: false,
    }
}

/// Spans that stand beside or inside the call that they belong to.
pub(super) const NO_TOOL_CALLS: &[Name] = &[
    ("tool failure", CREWAI),
    ("execute_tool (merged)", GOOGLE),
    ("MCPToolExecutor.call_tool", OPENHANDS),
];

/// The span of a call over MCP, from the client or the server.
pub(super) const MCP_CALL: (Sign, &str) =
    (Sign::Attribute("mcp.method.name", "tools/call"), CONVENTION);
/// What the name of a library holds that records what a client or a server of MCP does.
pub(super) const OF_MCP: &str = "mcp";
/// What an agent calls every tool of MCP. The span of the client inside it has the real name.
pub(super) const ANY_MCP_TOOL: Name = ("MCPToolAction", OPENHANDS);

/// Steps around others.
pub(super) const CHAINS: &[(Sign, &str)] = &[
    (
        Sign::Attribute("openinference.span.kind", "CHAIN"),
        OPENINFERENCE,
    ),
    (Sign::Attribute("langsmith.span.kind", "chain"), LANGSMITH),
];
/// A library that marks a step of a graph as an agent if its name contains `agent`, so that this mark
/// says nothing.
pub(super) const MARKS_BY_NAME: Name = ("openinference.instrumentation.langchain", OPENINFERENCE);
/// Agents that always work for a team or a conversation, which has a span of its own around them. The
/// agents of a team of AutoGen write a trace each.
pub(super) const MEMBERS: &[(Sign, &str)] = &[
    (Sign::SpanEnd("._execute_core"), OPENINFERENCE),
    (Sign::Span("conversation.run"), OPENHANDS),
    (Sign::Span("conversation.arun"), OPENHANDS),
    (Sign::SpanStart("autogen process "), AUTOGEN),
];
/// Questions to a model.
pub(super) const MODEL_CALLS: &[(Sign, &str)] = &[
    (Sign::Operation("chat"), CONVENTION),
    (Sign::Operation("generate_content"), CONVENTION),
    (Sign::Operation("text_completion"), CONVENTION),
    (Sign::Operation("llm_call"), GEMINI),
    (Sign::Span("claude_code.llm_request"), CLAUDE_CODE),
    (Sign::Span("run_sampling_request"), CODEX),
    (Sign::SpanEnd(".doGenerate"), AI_SDK),
    (Sign::SpanEnd(".doStream"), AI_SDK),
    (
        Sign::Attribute("openinference.span.kind", "LLM"),
        OPENINFERENCE,
    ),
    (Sign::Attribute("lmnr.span.type", "LLM"), OPENHANDS),
];
/// The start of attributes that only a question to a model has. It often has too many of them, and
/// then the one that says what it is can be gone.
pub(super) const OF_MODEL_CALLS: Name = ("llm.", OPENINFERENCE);

/// The spans of agents, and those around several agents that belong to one run.
pub(super) const AGENTS: &[(Sign, &str)] = &[
    (Sign::OperationStart("invoke_"), CONVENTION),
    (Sign::Operation("agent_call"), GEMINI),
    (Sign::Operation("user_prompt"), GEMINI),
    (Sign::Span("claude_code.interaction"), CLAUDE_CODE),
    (Sign::Span("session_task.turn"), CODEX),
    (Sign::Span("invocation"), GOOGLE),
    (Sign::Span("workflow.run"), MICROSOFT),
    (Sign::Span("conversation"), OPENHANDS),
    (Sign::Span("ai.generateText"), AI_SDK),
    (Sign::Span("ai.streamText"), AI_SDK),
    (
        Sign::Attribute("openinference.span.kind", "AGENT"),
        OPENINFERENCE,
    ),
    (
        Sign::Attribute("traceloop.span.kind", "workflow"),
        OPENLLMETRY,
    ),
    (Sign::Attribute("traceloop.span.kind", "agent"), OPENLLMETRY),
];

/// Calls that a subagent made if they have this attribute.
pub(super) const OF_SUBAGENT: &[(Sign, &str, &str)] =
    &[(Sign::Span("claude_code.tool"), "agent_id", CLAUDE_CODE)];
/// An attribute that only the traces of subagents have, if these have traces of their own.
pub(super) const TRACE_OF_SUBAGENT: &[Name] = &[(
    "lmnr.association.properties.metadata.delegate.parent_trace_id",
    OPENHANDS,
)];
pub(super) const OPERATION: &str = "gen_ai.operation.name";
/// The operations whose meaning is known, besides those of agents and calls.
pub(super) const OPERATIONS: &[Name] = &[
    ("chat", CONVENTION),
    ("generate_content", CONVENTION),
    ("text_completion", CONVENTION),
    ("create_agent", CONVENTION),
    ("plan", CONVENTION),
    ("embeddings", CONVENTION),
    ("retrieval", CONVENTION),
    ("fetch_response", CONVENTION),
    ("realtime_inference", CONVENTION),
    ("user_speech", CONVENTION),
    ("llm_call", GEMINI),
    ("system_prompt", GEMINI),
    ("schedule_tool_calls", GEMINI),
    ("agent_step", AI_SDK),
    ("rerank", AI_SDK),
    ("decide", AI_SDK),
    ("extract", AI_SDK),
    ("execute_event_loop_cycle", STRANDS),
    ("execute_task", CREWAI),
    ("execute_method", CREWAI),
    ("execute_hook", COPILOT),
    ("chain", LANGSMITH),
    ("parser", LANGSMITH),
    ("compact_events", GOOGLE),
];
/// The whole talk with a model, and what it answered.
pub(super) const TALK: &[Name] = &[
    ("gen_ai.input.messages", GEMINI),
    ("gen_ai.output.messages", GEMINI),
];
/// What stands in the talk for each call that the model asked for.
pub(super) const ASKED: Name = ("\"functionCall\":", GEMINI);
/// Attributes that sort spans in the way of one tool.
pub(super) const KINDS: &[Name] = &[
    ("openinference.span.kind", OPENINFERENCE),
    ("traceloop.span.kind", OPENLLMETRY),
    ("lmnr.span.type", OPENHANDS),
    ("langsmith.span.kind", LANGSMITH),
];

// The first of these attributes that a span has counts.

pub(super) const TOOL: &[Name] = &[
    ("gen_ai.tool.name", CONVENTION),
    ("tool.name", OPENINFERENCE),
    ("tool_name", CLAUDE_CODE),
    ("ai.toolCall.name", AI_SDK),
];
/// The name of a tool, an agent or any other step.
pub(super) const ENTITY: Name = ("traceloop.entity.name", OPENLLMETRY);
/// Words in the name of a span, with the name of the tool after them.
pub(super) const TOOL_IN_SPAN: &[Name] =
    &[("execute_tool ", CONVENTION), ("tools/call ", CONVENTION)];
/// What the name of a span holds that hands the work over to another agent. It names no tool, so this
/// is what the tool is called.
pub(super) const HANDOFF: Name = ("handoff", OPENINFERENCE);

pub(super) const AGENT_NAME: &[Name] = &[
    ("gen_ai.agent.name", CONVENTION),
    ("gen_ai.workflow.name", CONVENTION),
    ("agent.name", OPENINFERENCE),
    ("graph.node.id", OPENINFERENCE),
    ENTITY,
];
pub(super) const CONVERSATION: &[Name] = &[
    ("gen_ai.conversation.id", CONVENTION),
    ("session.id", CLAUDE_CODE),
    ("conversation.id", CODEX),
    ("thread.id", CODEX),
    ("gcp.vertex.agent.session_id", GOOGLE),
];
pub(super) const SERVICE: &str = "service.name";
/// Which instance of a service a program is.
pub(super) const INSTANCE: [&str; 2] = ["service.instance.id", "host.id"];
pub(super) const MODEL: &[Name] = &[
    ("gen_ai.response.model", CONVENTION),
    ("gen_ai.request.model", CONVENTION),
    ("model", CLAUDE_CODE),
    ("llm.model_name", OPENINFERENCE),
    ("ai.response.model", AI_SDK),
    ("ai.model.id", AI_SDK),
];
/// Why a span failed.
pub(super) const ERROR: &str = "error.type";
/// What says so in a failed span that does not.
pub(super) const ERROR_IN_EVENT: InEvent = ("exception", "exception.type", PYDANTIC);
/// Calls that were asked for but never ran, because the tool does not exist or its arguments were not
/// valid.
pub(super) const NOT_RUN: &[(Sign, &str)] = &[
    (
        Sign::Attribute("pydantic_ai.tool.failure_stage", "validation"),
        PYDANTIC,
    ),
    (
        Sign::AttributeStart("lmnr.span.input", "{\"tool_input\":"),
        OPENHANDS,
    ),
];

/// How an attribute holds the arguments of a call.
#[derive(Clone, Copy)]
pub(super) enum Form {
    /// All of them, as a structure or as JSON.
    All,
    /// The text of the one with this name, which a tool cuts if it is as long as this.
    One(&'static str, usize),
    /// All of them, or the text of the only one without its name.
    AllOrText,
}

/// The first of these attributes that a call has counts.
pub(super) const ARGUMENTS: &[(&str, Form, &str)] = &[
    ("gen_ai.tool.call.arguments", Form::All, CONVENTION),
    ("gcp.vertex.agent.tool_call_args", Form::All, GOOGLE),
    ("ai.toolCall.args", Form::All, AI_SDK),
    ("input.value", Form::AllOrText, OPENINFERENCE),
    ("traceloop.entity.input", Form::All, OPENLLMETRY),
    ("lmnr.span.input", Form::All, OPENHANDS),
    (
        "full_command",
        Form::One("command", usize::MAX),
        CLAUDE_CODE,
    ),
    ("file_path", Form::One("file_path", usize::MAX), CLAUDE_CODE),
    ("tool_input", Form::All, CLAUDE_CODE),
    (
        "github.copilot.tool.parameters.command",
        Form::One("command", 256),
        COPILOT,
    ),
    ("gen_ai.input.messages", Form::All, GEMINI),
    ("gen_ai.prompt", Form::All, LANGSMITH),
];
/// What holds the arguments of a call that has none of them.
pub(super) const ARGUMENTS_IN_EVENT: InEvent = ("gen_ai.tool.message", "content", STRANDS);
/// The end of the name of an attribute that says that another one was cut.
pub(super) const CUT: Name = ("_truncated", CLAUDE_CODE);

/// Libraries that write the arguments into an object with other fields, and where they stand in it.
/// The first of these places that holds an object counts.
pub(super) const PACKED: &[(&str, &[&str], &str)] = &[
    (
        "opentelemetry.instrumentation.langchain",
        &["/inputs", "/input_str"],
        OPENLLMETRY,
    ),
    (
        "opentelemetry.instrumentation.mcp.instrumentation",
        &["/arguments"],
        OPENLLMETRY,
    ),
    ("traceloop.tracer", &["/kwargs"], OPENLLMETRY),
    (
        "openinference.instrumentation.llama_index",
        &["/kwargs"],
        OPENINFERENCE,
    ),
    (
        "openinference.instrumentation.smolagents",
        &["/kwargs"],
        OPENINFERENCE,
    ),
    ("lmnr.tracer", &["/action/data", "/action"], OPENHANDS),
    ("gemini-cli", &["/args"], GEMINI),
];
