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
const LANGSMITH: &str = "LangSmith 0.14.9";
const AI_SDK: &str = "AI SDK 7.1.23";
const STRANDS: &str = "Strands Agents 1.71.0";
const GOOGLE: &str = "Google ADK 2.17.1";
const CREWAI: &str = "CrewAI 1.15.56";
const COPILOT: &str = "Copilot Chat of 2026-12-29";
const MICROSOFT: &str = "Microsoft Agent Framework 1.29.0";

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
    /// The name of the span.
    Span(&'static str),
    /// The start and the end of such a name.
    SpanLike(&'static str, &'static str),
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
    tool_call(Sign::Span("running tool"), PYDANTIC),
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

/// Spans that stand beside or around the call that they belong to.
pub(super) const NO_TOOL_CALLS: &[Name] = &[
    ("claude_code.tool.execution", CLAUDE_CODE),
    ("claude_code.tool.blocked_on_user", CLAUDE_CODE),
    ("schedule_tool_calls", GEMINI),
    ("tool failure", CREWAI),
];
/// Names that stand for several calls, each of which has a span of its own.
pub(super) const NO_TOOLS: &[Name] = &[("(merged tools)", GOOGLE)];

/// The span of a call over MCP, from the client or the server.
pub(super) const MCP_CALL: (Sign, &str) =
    (Sign::Attribute("mcp.method.name", "tools/call"), CONVENTION);
/// The span of a server around the calls that it answers. The call right inside names the tool.
pub(super) const SERVER: (Sign, &str) = (
    Sign::Attribute("traceloop.span.kind", "server"),
    OPENLLMETRY,
);
/// What an agent calls every tool of MCP, whichever it is.
pub(super) const ANY_MCP_TOOL: Name = ("MCPToolAction", OPENHANDS);

/// What a span says about who works below it.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Agent {
    /// It only starts agents, which all belong to the same run.
    Runner,
    /// The first step of a trace. Nothing in it says whether it is one run or starts several.
    First,
    /// It asks a model or calls tools itself. Another agent inside it is its subagent.
    Worker,
}

/// Steps around others, which can be a whole graph of them.
pub(super) const CHAINS: &[(Sign, &str)] = &[
    (
        Sign::Attribute("openinference.span.kind", "CHAIN"),
        OPENINFERENCE,
    ),
    (Sign::Attribute("langsmith.span.kind", "chain"), LANGSMITH),
];
/// Libraries that write a span for every step of a graph. If such a step is marked as an agent, only
/// its name says so, because it contains `agent`.
pub(super) const GRAPHS: &[Name] = &[
    ("openinference.instrumentation.langchain", OPENINFERENCE),
    ("langsmith", LANGSMITH),
];
/// An agent that can stand in a team, a crew or a graph, or alone.
pub(super) const NODE: Name = ("graph.node.id", OPENINFERENCE);
/// Spans of agents that stand in another one. That one says whether this is a subagent.
pub(super) const PARTS: &[Name] = &[
    ("conversation.run", OPENHANDS),
    ("conversation.arun", OPENHANDS),
];
/// The agent around this one, or the one before it.
pub(super) const NODE_BEFORE: Name = ("graph.node.parent_id", OPENINFERENCE);
/// The end of the name of an agent that always works for a crew.
pub(super) const IN_CREW: Name = ("._execute_core", OPENINFERENCE);
/// Questions to a model.
pub(super) const MODEL_CALLS: &[(Sign, &str)] = &[
    (Sign::Operation("chat"), CONVENTION),
    (Sign::Operation("generate_content"), CONVENTION),
    (Sign::Operation("text_completion"), CONVENTION),
    (Sign::Operation("llm_call"), GEMINI),
    (Sign::Span("claude_code.llm_request"), CLAUDE_CODE),
    (Sign::Span("run_sampling_request"), CODEX),
    (Sign::SpanLike("ai.", ".doGenerate"), AI_SDK),
    (Sign::SpanLike("ai.", ".doStream"), AI_SDK),
    (
        Sign::Attribute("openinference.span.kind", "LLM"),
        OPENINFERENCE,
    ),
    (Sign::Attribute("lmnr.span.type", "LLM"), OPENHANDS),
];
/// The start of attributes that only a question to a model has. It often has too many of them, and
/// then the one that says what it is can be gone.
pub(super) const OF_MODEL_CALLS: &[Name] =
    &[("llm.", OPENINFERENCE), ("gen_ai.prompt", OPENLLMETRY)];

/// How to know the span of an agent. The first row that fits counts.
pub(super) const AGENTS: &[(Sign, Agent, &str)] = &[
    (Sign::Operation("invoke_agent"), Agent::Worker, CONVENTION),
    (Sign::OperationStart("invoke_"), Agent::Runner, CONVENTION),
    (Sign::Operation("agent_call"), Agent::Worker, GEMINI),
    (Sign::Operation("user_prompt"), Agent::Worker, GEMINI),
    (
        Sign::Span("claude_code.interaction"),
        Agent::Worker,
        CLAUDE_CODE,
    ),
    (Sign::Span("codex.exec"), Agent::Runner, CODEX),
    (Sign::Span("session_loop"), Agent::Runner, CODEX),
    (Sign::Span("session_task.turn"), Agent::Worker, CODEX),
    (Sign::Span("agent run"), Agent::Worker, PYDANTIC),
    (Sign::Span("invocation"), Agent::Runner, GOOGLE),
    (Sign::Span("workflow.run"), Agent::Runner, MICROSOFT),
    (Sign::Span("conversation"), Agent::Runner, OPENHANDS),
    (Sign::Span("conversation.run"), Agent::Worker, OPENHANDS),
    (Sign::Span("conversation.arun"), Agent::Worker, OPENHANDS),
    (Sign::Span("ai.generateText"), Agent::Worker, AI_SDK),
    (Sign::Span("ai.streamText"), Agent::Worker, AI_SDK),
    (
        Sign::Attribute("openinference.span.kind", "AGENT"),
        Agent::Worker,
        OPENINFERENCE,
    ),
    (
        Sign::Attribute("traceloop.span.kind", "workflow"),
        Agent::Runner,
        OPENLLMETRY,
    ),
    (
        Sign::Attribute("traceloop.span.kind", "agent"),
        Agent::Worker,
        OPENLLMETRY,
    ),
];

/// Calls that a subagent made if they have this attribute.
pub(super) const OF_SUBAGENT: &[(Sign, &str, &str)] =
    &[(Sign::Span("claude_code.tool"), "agent_id", CLAUDE_CODE)];
/// An attribute that only the traces of subagents have, if these have traces of their own.
pub(super) const TRACE_OF_SUBAGENT: &[Name] = &[(
    "lmnr.association.properties.metadata.delegate.parent_trace_id",
    OPENHANDS,
)];
/// No tool and no library has a longer name than this many bytes. Such a text can stand above any
/// number of spans, so it is not compared with what they say.
pub(super) const LONGEST_NAME: usize = 1024;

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
/// The start of the name of a span that hands the work over to another agent. It names no tool, so
/// this is what the tool is called.
pub(super) const HANDOFF: Name = ("handoff", OPENINFERENCE);

pub(super) const AGENT_NAME: &[Name] = &[
    ("gen_ai.agent.name", CONVENTION),
    ("gen_ai.workflow.name", CONVENTION),
    ("agent_name", PYDANTIC),
    ("agent.name", OPENINFERENCE),
    NODE,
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
/// What a call has that was asked for but never ran, because its arguments were not valid.
pub(super) const NOT_RUN: (Sign, &str) = (
    Sign::Attribute("pydantic_ai.tool.failure_stage", "validation"),
    PYDANTIC,
);

/// How an attribute holds the arguments of a call.
#[derive(Clone, Copy)]
pub(super) enum Form {
    /// All of them, as a structure or as JSON.
    All,
    /// The text of the one with this name, which a tool cuts if it is as long as this.
    One(&'static str, usize),
    /// All of them, or an object with only this field, which holds all of them.
    AllOrIn(&'static str),
}

/// The first of these attributes that a call has counts.
pub(super) const ARGUMENTS: &[(&str, Form, &str)] = &[
    ("gen_ai.tool.call.arguments", Form::All, CONVENTION),
    ("gcp.vertex.agent.tool_call_args", Form::All, GOOGLE),
    ("tool_arguments", Form::All, PYDANTIC),
    ("ai.toolCall.args", Form::All, AI_SDK),
    ("input.value", Form::All, OPENINFERENCE),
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
    ("gen_ai.prompt", Form::AllOrIn("input"), LANGSMITH),
];
/// What holds the arguments of a call that has none of them.
pub(super) const ARGUMENTS_IN_EVENT: InEvent = ("gen_ai.tool.message", "content", STRANDS);
/// The end of the name of an attribute that says that another one was cut.
pub(super) const CUT: Name = ("_truncated", CLAUDE_CODE);

/// Attributes that pack the arguments into an object of their own. It has the first of these
/// fields, and one of the others holds the arguments.
pub(super) const PACKED: &[(&str, &str, &[&str], &str)] = &[
    (
        "gen_ai.tool.call.arguments",
        "input_str",
        &["inputs", "input_str"],
        OPENLLMETRY,
    ),
    (
        "traceloop.entity.input",
        "input_str",
        &["inputs", "input_str"],
        OPENLLMETRY,
    ),
    ("traceloop.entity.input", "kwargs", &["kwargs"], OPENLLMETRY),
    ("lmnr.span.input", "action", &["action"], OPENHANDS),
    ("gen_ai.input.messages", "callId", &["args"], GEMINI),
];
