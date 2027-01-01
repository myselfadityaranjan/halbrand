//! Makes runs whose calls are known, writes them as the known programs do, and damages the files.
//! Whatever happens to a file, a run counts with exactly the calls that its agent made, or not at
//! all. More files are made with `HALBRAND_RANDOM_FILES=100000 cargo test --release random`.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::iter;

use halbrand_traces::{read_traces, Spans, ToolMap, Trace, TraceError};
use serde_json::json;

/// The name of a span and its attributes.
type Kind = (&'static str, &'static [(&'static str, &'static str)]);

/// How a program writes its runs.
struct Program {
    name: &'static str,
    /// The library that writes its spans.
    library: &'static str,
    /// What stands around its agents.
    around: &'static [Kind],
    agent: Option<Kind>,
    /// Whether several agents work one after the other in the same run.
    is_crew: bool,
    /// Whether only subagents have a span of their own. Each question to a model and each group of
    /// calls of a run is then a trace of its own, unless a job stands around them.
    is_spread: bool,
    /// What stands around each question to a model, and around each group of calls.
    around_question: Option<Kind>,
    around_calls: Option<Kind>,
    question: Kind,
    call: Kind,
    /// Where the name of the tool stands. Without one, it is the name of the span.
    tool: Option<&'static str>,
    /// What marks the call of a subagent that has no span of its own.
    of_subagent: Option<&'static str>,
    conversation: &'static str,
}

const OPERATION: &str = "gen_ai.operation.name";
const INFERENCE: &str = "openinference.span.kind";
const FIRST_MS: u64 = 1_798_624_800_000;
const MCP_CLIENT: Kind = ("tools/call", &[("mcp.method.name", "tools/call")]);
const MCP_LIBRARY: &str = "mcp-python-sdk";

const CONVENTION: Program = Program {
    name: "the convention",
    library: "an.agent",
    around: &[],
    agent: Some(("invoke_agent coder", &[(OPERATION, "invoke_agent")])),
    is_crew: false,
    is_spread: false,
    around_question: None,
    around_calls: None,
    question: ("chat", &[(OPERATION, "chat")]),
    call: ("execute_tool", &[(OPERATION, "execute_tool")]),
    tool: Some("gen_ai.tool.name"),
    of_subagent: None,
    conversation: "gen_ai.conversation.id",
};

const GRAPH: Program = Program {
    name: "a graph of LangGraph",
    library: "openinference.instrumentation.langchain",
    around: &[("coder", &[(INFERENCE, "CHAIN")])],
    agent: None,
    around_question: Some(("model", &[(INFERENCE, "CHAIN")])),
    around_calls: Some(("tools", &[(INFERENCE, "CHAIN")])),
    question: ("ChatOpenAI", &[(INFERENCE, "LLM")]),
    call: ("tool", &[(INFERENCE, "TOOL")]),
    tool: Some("tool.name"),
    conversation: "session.id",
    ..CONVENTION
};

const PROGRAMS: [Program; 11] = [
    CONVENTION,
    GRAPH,
    Program {
        name: "a graph with a step that is called agent",
        around_question: Some(("agent", &[(INFERENCE, "AGENT")])),
        ..GRAPH
    },
    Program {
        name: "a workflow of the convention",
        around: &[("invoke_workflow", &[(OPERATION, "invoke_workflow")])],
        is_crew: true,
        ..CONVENTION
    },
    Program {
        name: "a crew of OpenInference",
        library: "openinference.instrumentation.crewai",
        around: &[("Crew.kickoff", &[(INFERENCE, "CHAIN")])],
        agent: Some((
            "coder._execute_core",
            &[(INFERENCE, "AGENT"), ("graph.node.id", "coder")],
        )),
        is_crew: true,
        question: ("OpenAI", &[(INFERENCE, "LLM")]),
        call: ("tool", &[(INFERENCE, "TOOL")]),
        tool: Some("tool.name"),
        conversation: "session.id",
        ..CONVENTION
    },
    Program {
        name: "OpenLLMetry",
        library: "opentelemetry.instrumentation.openai_agents",
        around: &[("Agent Workflow", &[("traceloop.span.kind", "workflow")])],
        agent: Some(("coder.agent", &[("traceloop.span.kind", "agent")])),
        call: ("a.tool", &[("traceloop.span.kind", "tool")]),
        tool: Some("traceloop.entity.name"),
        conversation: "session.id",
        ..CONVENTION
    },
    Program {
        name: "Claude Code",
        library: "claude_code",
        agent: Some(("claude_code.interaction", &[])),
        question: ("claude_code.llm_request", &[]),
        call: ("claude_code.tool", &[]),
        tool: Some("tool_name"),
        of_subagent: Some("agent_id"),
        conversation: "session.id",
        ..CONVENTION
    },
    Program {
        name: "Codex",
        library: "codex_exec",
        around: &[("turn/start", &[]), ("op.dispatch.turn_input", &[])],
        agent: Some(("session_task.turn", &[])),
        question: ("run_sampling_request", &[]),
        call: ("", &[("codex.tool.phase", "dispatch")]),
        tool: None,
        conversation: "thread.id",
        ..CONVENTION
    },
    Program {
        name: "Gemini CLI",
        library: "gemini-cli",
        agent: Some(("agent_call", &[(OPERATION, "agent_call")])),
        is_spread: true,
        around_calls: Some(("schedule_tool_calls", &[(OPERATION, "schedule_tool_calls")])),
        question: ("llm_call", &[(OPERATION, "llm_call")]),
        call: ("tool_call", &[(OPERATION, "tool_call")]),
        ..CONVENTION
    },
    Program {
        name: "the AI SDK",
        library: "ai",
        agent: Some(("ai.generateText", &[])),
        question: ("ai.generateText.doGenerate", &[]),
        call: ("ai.toolCall", &[]),
        tool: Some("ai.toolCall.name"),
        conversation: "session.id",
        ..CONVENTION
    },
    Program {
        name: "OpenHands",
        library: "lmnr.tracer",
        around: &[("conversation", &[])],
        agent: Some(("conversation.run", &[])),
        around_question: Some(("agent.step", &[])),
        question: ("litellm.completion", &[("lmnr.span.type", "LLM")]),
        call: ("", &[("lmnr.span.type", "TOOL")]),
        tool: None,
        conversation: "session.id",
        ..CONVENTION
    },
];

/// Random numbers that are the same each time.
struct Dice(u64);

impl Dice {
    fn below(&mut self, end: u64) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mixed = (self.0 ^ (self.0 >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        let mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        (mixed ^ (mixed >> 31)) % end
    }

    fn is_in(&mut self, percent: u64) -> bool {
        self.below(100) < percent
    }
}

/// One span that a program made, whether or not it will be in the file.
#[derive(Clone)]
struct Made {
    trace: u64,
    parent: Option<u64>,
    name: String,
    fields: Vec<(&'static str, String)>,
    times: (u64, u64),
    kind: u64,
    program: &'static str,
    library: &'static str,
    is_remote: bool,
    /// The number of the run, if its own program wrote it.
    run: Option<usize>,
    /// The call that it recorded.
    call: Option<usize>,
    /// Whether it shows that an agent or something like it was there.
    is_work: bool,
}

/// Who made a call: the agent of a run, or somebody else such as its subagent.
#[derive(Clone, Copy, PartialEq)]
enum By {
    Agent,
    Other,
}

/// How a server took part in a call.
#[derive(Clone, Copy, PartialEq)]
enum Server {
    None,
    /// Its spans stand inside the call, with or without the span of the client.
    Linked {
        has_client: bool,
    },
    /// They stand below the first span of a run, where the program connected to it. That can be
    /// another run than the one that made the call.
    Beside,
    /// They stand in a trace of their own, with or without a gateway in between.
    Apart {
        has_gateway: bool,
    },
    /// Only the client wrote a span, beside that of the agent or instead of it.
    Client {
        is_instead: bool,
    },
    /// It is no server of MCP, and wrote a span without the name of a tool.
    Database,
}

/// The programs that write into one file. The id of a span is its number.
struct World {
    dice: Dice,
    now: u64,
    /// No two spans begin at the same time, so that a call can be known by it.
    times: HashSet<u64>,
    /// Whether runs go on at the same time.
    is_parallel: bool,
    /// Whether the spans of some servers and clients are not linked to the calls, or stand there
    /// instead of them. Then a complete run can be refused.
    has_unlinked: bool,
    /// Whether agents start others without a call. Then a complete run can be refused.
    has_uncalled: bool,
    spans: Vec<Made>,
    /// The first span of each run.
    tops: Vec<usize>,
    /// The parts of runs that stand in no span of their own program.
    loose: Vec<usize>,
    /// The run of each call, and who made it.
    calls: Vec<(usize, By)>,
    traces: u64,
}

/// Where a program works.
struct Place<'a> {
    program: &'a Program,
    run: usize,
    conversation: Option<String>,
}

impl World {
    fn tick(&mut self) -> u64 {
        self.now += 1 + self.dice.below(500);
        while !self.times.insert(self.now) {
            self.now += 1;
        }
        self.now
    }

    /// Opens a span of a kind that says nothing special.
    fn open(&mut self, trace: u64, parent: Option<u64>, name: &str) -> usize {
        let start = self.tick();
        self.spans.push(Made {
            trace,
            parent,
            name: name.to_owned(),
            fields: Vec::new(),
            times: (start, 0),
            kind: 1,
            program: "app",
            library: "",
            is_remote: false,
            run: None,
            call: None,
            is_work: false,
        });
        self.spans.len() - 1
    }

    fn close(&mut self, span: usize) {
        self.spans[span].times.1 = self.tick();
    }

    fn open_kind(&mut self, place: &Place, parent: usize, (name, fields): Kind) -> usize {
        let trace = self.spans[parent].trace;
        let at = self.open(trace, Some(parent as u64), name);
        let span = &mut self.spans[at];
        (span.run, span.library) = (Some(place.run), place.program.library);
        let fields = fields
            .iter()
            .map(|(name, value)| (*name, (*value).to_owned()));
        let conversation = place.conversation.clone();
        let conversation = conversation.map(|name| (place.program.conversation, name));
        span.fields = fields.chain(conversation).collect();
        at
    }

    /// An agent with everything around it, or several of them.
    fn work(&mut self, place: &Place, parent: usize, by: By, depth: u64) {
        let program = place.program;
        let mut open = Vec::new();
        for kind in program.around {
            let above = open.last().copied().unwrap_or(parent);
            open.push(self.open_kind(place, above, *kind));
        }
        let above = open.last().copied().unwrap_or(parent);
        // Of a graph, its own span is that of the agent.
        if program.agent.is_none() {
            self.spans[above].is_work = true;
        }
        let is_loose = program.is_spread && depth == 0;
        let agents = if program.is_crew {
            1 + self.dice.below(3)
        } else {
            1
        };
        for _ in 0..agents {
            let Some(kind) = program.agent.filter(|_| !is_loose) else {
                self.turns(place, above, by, depth);
                continue;
            };
            let agent = self.open_kind(place, above, kind);
            self.spans[agent].is_work = true;
            self.turns(place, agent, by, depth);
            self.close(agent);
        }
        open.into_iter().rev().for_each(|span| self.close(span));
    }

    fn turns(&mut self, place: &Place, agent: usize, by: By, depth: u64) {
        let program = place.program;
        let is_loose = program.is_spread && depth == 0;
        let mut asked_calls = 0;
        for _ in 0..1 + self.dice.below(2) {
            let asked = self.ask(place, agent, is_loose, asked_calls);
            let calls = self.dice.below(3);
            if calls == 0 {
                continue;
            }
            if program.is_spread {
                asked_calls += calls;
                let answer = r#"{"functionCall":{}}"#.repeat(calls as usize);
                let fields = &mut self.spans[asked].fields;
                fields.push(("gen_ai.output.messages", answer));
            }
            let step = program
                .around_calls
                .map(|kind| self.open_kind(place, agent, kind));
            if let Some(step) = step.filter(|_| is_loose) {
                self.set_loose(step, agent);
            }
            let mut last_end = 0;
            for _ in 0..calls {
                let server = self.server();
                let call = self.call(place, step.unwrap_or(agent), (by, depth), server);
                let (start, end) = self.spans[call].times;
                last_end = end.max(last_end);
                // The next one can begin while this one goes on.
                if self.dice.is_in(20) {
                    self.now = start + 1;
                }
            }
            self.now = self.now.max(last_end);
            step.into_iter().for_each(|span| self.close(span));
            // No call says that this one is a subagent. A graph in an agent is a part of it.
            let program = &PROGRAMS[self.dice.below(PROGRAMS.len() as u64) as usize];
            let is_agent = place.program.agent.is_some() && !is_loose && depth == 0;
            if self.has_uncalled && is_agent && self.dice.is_in(30) {
                let helper = Place {
                    program,
                    conversation: None,
                    ..*place
                };
                let by = program.agent.map_or(by, |_| By::Other);
                self.work(&helper, agent, by, 2);
            }
        }
        // Only its last answer shows that such a run is over.
        if is_loose {
            self.ask(place, agent, is_loose, asked_calls);
        }
    }

    /// Asks the model, which is told all calls that it asked for before.
    fn ask(&mut self, place: &Place, agent: usize, is_loose: bool, before: u64) -> usize {
        let step = place.program.around_question;
        let step = step.map(|kind| self.open_kind(place, agent, kind));
        let asked = self.open_kind(place, step.unwrap_or(agent), place.program.question);
        self.spans[asked].is_work = true;
        if place.program.is_spread {
            let talk = r#"{"functionCall":{}}"#.repeat(before as usize);
            let fields = &mut self.spans[asked].fields;
            fields.push(("gen_ai.input.messages", talk));
        }
        if is_loose {
            self.set_loose(asked, agent);
        }
        self.close(asked);
        step.into_iter().for_each(|span| self.close(span));
        asked
    }

    /// Moves a part of a run into a trace of its own, unless a job stands around the run.
    fn set_loose(&mut self, part: usize, around: usize) {
        if self.spans[around].name != "job" {
            self.traces += 1;
            (self.spans[part].trace, self.spans[part].parent) = (self.traces, None);
        }
        self.loose.push(part);
    }

    fn server(&mut self) -> Server {
        match self.dice.below(16) {
            0 | 1 => Server::Linked { has_client: true },
            2 => Server::Linked { has_client: false },
            3 if self.has_unlinked => Server::Beside,
            4 if self.has_unlinked => Server::Apart { has_gateway: true },
            5 if self.has_unlinked => Server::Apart { has_gateway: false },
            6 | 7 if self.has_unlinked => Server::Client {
                is_instead: self.dice.is_in(50),
            },
            8 | 9 => Server::Database,
            _ => Server::None,
        }
    }

    fn call(
        &mut self,
        place: &Place,
        parent: usize,
        (by, depth): (By, u64),
        server: Server,
    ) -> usize {
        let number = self.calls.len();
        self.calls.push((place.run, by));
        if server == (Server::Client { is_instead: true }) {
            return self.client(place, parent, number);
        }
        let tool = match server {
            Server::None => format!("read_{number}"),
            _ => format!("mcp__shop__{}", self.tool_of_server(number)),
        };
        let at = self.open_kind(place, parent, place.program.call);
        let span = &mut self.spans[at];
        (span.call, span.is_work) = (Some(number), true);
        match place.program.tool {
            Some(name) => span.fields.push((name, tool)),
            None => span.name = tool,
        }
        if let (By::Other, Some(mark)) = (by, place.program.of_subagent) {
            span.fields.push((mark, "helper".to_owned()));
        }
        match server {
            Server::None if depth < 2 && self.dice.is_in(12) => {
                self.work(place, at, By::Other, depth + 1);
            }
            Server::None => {}
            Server::Client { .. } => {
                self.client(place, parent, number);
            }
            Server::Database => {
                let query = self.open(self.spans[at].trace, Some(at as u64), "SELECT");
                (self.spans[query].program, self.spans[query].is_remote) = ("db", true);
                self.close(query);
            }
            server => self.serve(at, number, server),
        }
        self.close(at);
        at
    }

    /// Calls that go on at the same time have other tools, because nothing else tells them apart.
    fn tool_of_server(&self, number: usize) -> String {
        match self.is_parallel {
            true => format!("buy_{number}"),
            false => format!("buy_{}", number % 3),
        }
    }

    /// What a client of MCP recorded about a call.
    fn client(&mut self, place: &Place, parent: usize, number: usize) -> usize {
        let at = self.open_kind(place, parent, MCP_CLIENT);
        let name = format!("tools/call {}", self.tool_of_server(number));
        let span = &mut self.spans[at];
        (span.name, span.library) = (name, MCP_LIBRARY);
        (span.kind, span.call, span.is_work) = (3, Some(number), true);
        self.close(at);
        at
    }

    /// What a server of MCP and those before it recorded about a call.
    fn serve(&mut self, call: usize, number: usize, server: Server) {
        let mut trace = self.spans[call].trace;
        let mut parent = Some(call as u64);
        let mut has_client = false;
        match server {
            Server::Linked { has_client: has } => has_client = has,
            Server::Beside => {
                let run = self.dice.below(self.tops.len() as u64) as usize;
                let top = self.tops[run];
                (trace, parent) = (self.spans[top].trace, Some(top as u64));
            }
            Server::Apart { has_gateway } => {
                self.traces += 1;
                (trace, parent, has_client) = (self.traces, None, has_gateway);
            }
            _ => {}
        }
        let mut open = Vec::new();
        let request = match server {
            Server::Apart { has_gateway: true } => Some((2, "gateway")),
            Server::Linked { has_client: false } => Some((3, "app")),
            _ => None,
        };
        if let Some((kind, program)) = request {
            let request = self.open(trace, parent, "POST /mcp");
            (self.spans[request].kind, self.spans[request].program) = (kind, program);
            parent = Some(request as u64);
            open.push(request);
        }
        let is_unnamed = self.has_unlinked && self.dice.is_in(20);
        let mut record = |world: &mut Self, kind, program| {
            let at = world.open(trace, parent, "tools/call");
            let tool = world.tool_of_server(number);
            let span = &mut world.spans[at];
            (span.kind, span.program, span.call) = (kind, program, Some(number));
            span.library = MCP_LIBRARY;
            span.is_remote = parent.is_some() && kind == 2;
            span.fields = vec![("mcp.method.name", "tools/call".to_owned())];
            if !is_unnamed {
                span.fields.push(("gen_ai.tool.name", tool));
            }
            parent = Some(at as u64);
            open.push(at);
        };
        if has_client {
            let program = if server == (Server::Apart { has_gateway: true }) {
                "gateway"
            } else {
                "app"
            };
            record(self, 3, program);
        }
        record(self, 2, "shop");
        open.into_iter().rev().for_each(|span| self.close(span));
    }
}

/// What is left of a file.
struct File {
    world: World,
    /// The spans that are in it, and whether that is a copy from before the end of the span.
    kept: Vec<(usize, bool)>,
    /// Whether it proves all runs.
    is_complete: bool,
    /// Whether spans say that the one above them is of another program. Old exporters do not.
    has_flags: bool,
    /// When a program was stopped.
    stopped_at: u64,
    /// When the first span of each run ended, if the program did not wait for the others.
    ends: Vec<u64>,
    is_job: bool,
    /// By how much the clocks of the servers are ahead.
    ahead: u64,
    about: String,
}

fn make(seed: u64) -> File {
    let mut world = World {
        dice: Dice(seed),
        now: 0,
        times: HashSet::new(),
        is_parallel: false,
        has_unlinked: false,
        has_uncalled: false,
        spans: Vec::new(),
        tops: Vec::new(),
        loose: Vec::new(),
        calls: Vec::new(),
        traces: 1,
    };
    let runs = 1 + world.dice.below(3) as usize;
    let place = [
        "alone",
        "below a request",
        "below another program",
        "job",
        "lost job",
    ];
    let place = place[world.dice.below(5) as usize];
    let is_job = place.ends_with("job");
    world.is_parallel = world.dice.is_in(35);
    world.has_unlinked = world.dice.is_in(25);
    world.has_uncalled = world.dice.is_in(10);
    let is_parallel = world.is_parallel;
    let is_named = world.dice.is_in(50);
    // The runs can be the turns of one conversation.
    let is_talk = !is_job && !is_parallel && world.dice.is_in(30);
    // A program can answer before the work is over.
    let is_early = world.dice.is_in(15);
    let mut about = format!("seed {seed}, {place}, parallel {is_parallel}, named {is_named}");
    about = format!("{about}, talk {is_talk}, early {is_early}");
    let job = is_job.then(|| world.open(1, None, "job"));
    let (first, mut last) = (world.now, world.now);
    let mut ends = Vec::new();
    for run in 0..runs {
        let program = &PROGRAMS[world.dice.below(PROGRAMS.len() as u64) as usize];
        about = format!("{about}, {}", program.name);
        world.now = if is_parallel { first } else { last };
        if !is_job {
            world.traces += 1;
        }
        let trace = if is_job { 1 } else { world.traces };
        let around = match job {
            Some(job) => job,
            None => world.open(trace, None, "POST /run"),
        };
        let top = world.spans.len();
        world.tops.push(top);
        // All that names one conversation and stands in no agent is one run.
        let is_spread = program.is_spread;
        let number = if is_talk && !is_spread { runs } else { run };
        let place_of_run = Place {
            program,
            run,
            conversation: (is_named || is_spread).then(|| format!("conversation {number}")),
        };
        world.work(&place_of_run, around, By::Agent, 0);
        ends.push(u64::MAX);
        if is_early && !is_spread {
            let (start, end) = world.spans[top].times;
            ends[run] = start + 1 + world.dice.below(end - start);
            world.spans[top].times.1 = ends[run];
        }
        match place {
            "alone" => world.spans[top].parent = None,
            "below another program" | "lost job" => world.spans[top].is_remote = true,
            _ => {}
        }
        for part in std::mem::take(&mut world.loose) {
            world.spans[part].is_remote = place == "lost job";
        }
        if !is_job {
            world.close(around);
        }
        last = last.max(world.now);
    }
    world.now = last;
    job.into_iter().for_each(|job| world.close(job));

    let is_around = |span: &Made| ["job", "POST /run"].contains(&&*span.name);
    let all = 0..world.spans.len();
    let has_around = ["below a request", "job"].contains(&place);
    let mut kept: Vec<usize> = all
        .filter(|at| has_around || !is_around(&world.spans[*at]))
        .collect();
    let sent = kept.clone();
    // Without its own questions and calls, an agent looks like one that only starts others.
    let is_damaged = !world.has_uncalled && world.dice.is_in(75);
    let stopped_at = if is_damaged {
        damage(&mut world, &mut kept, runs, is_early)
    } else {
        u64::MAX
    };
    let mut early = Vec::new();
    if world.dice.is_in(30) {
        let share = [40, 95][world.dice.below(2) as usize];
        // Some programs send a span when it begins and once more when it ends.
        early = if is_damaged { sent } else { kept.clone() };
        early.retain(|at| world.spans[*at].times.0 < stopped_at && world.dice.is_in(share));
    }
    // Old exporters do not say that the span above the agent is of another program.
    let has_flags = world.dice.is_in(80);
    let has_unclear_top = !has_flags && ["lost job", "below another program"].contains(&place);
    let kept = kept.into_iter().map(|at| (at, false));
    let mut kept: Vec<_> = kept.chain(early.into_iter().map(|at| (at, true))).collect();
    for at in (1..kept.len()).rev() {
        let other = world.dice.below(at as u64 + 1) as usize;
        kept.swap(at, other);
    }
    let has_other_clock = is_damaged && world.dice.is_in(20);
    File {
        ahead: if has_other_clock {
            1 + world.dice.below(9000)
        } else {
            0
        },
        has_flags,
        is_complete: !(is_damaged || world.has_unlinked || world.has_uncalled || has_unclear_top),
        world,
        kept,
        stopped_at,
        ends,
        is_job,
        about,
    }
}

/// Loses some of the spans, as it happens to programs and exporters. Gives when a program was
/// stopped.
fn damage(world: &mut World, kept: &mut Vec<usize>, runs: usize, is_early: bool) -> u64 {
    let dice = &mut world.dice;
    let kind = dice.below(8);
    if kind == 7 {
        // What began after the end of a run looks like the next turn of its conversation.
        if !is_early {
            lose_context(world);
        }
        return u64::MAX;
    }
    let spans = &world.spans;
    match kind {
        0 => {
            let one = dice.below(kept.len() as u64) as usize;
            kept.remove(one);
        }
        1 => {
            let share = 5 + dice.below(60);
            kept.retain(|_| !dice.is_in(share));
        }
        // One program or all of them are stopped, so spans that have not ended are never sent.
        2 | 3 => {
            let end = 1 + dice.below(world.now);
            let run = dice.below(runs as u64) as usize;
            let is_stopped = |span: &Made| kind == 3 || span.run == Some(run);
            kept.retain(|at| spans[*at].times.1 < end || !is_stopped(&spans[*at]));
            return end;
        }
        // The exporter could not send some of them.
        4 => {
            kept.sort_by_key(|at| spans[*at].times.1);
            let first = dice.below(kept.len() as u64) as usize;
            let end = kept.len().min(first + 1 + dice.below(8) as usize);
            kept.drain(first..end);
        }
        // Only those that stand around others are lost.
        5 => {
            let parents: HashSet<_> = spans.iter().filter_map(|span| span.parent).collect();
            kept.retain(|at| !parents.contains(&(*at as u64)) || dice.is_in(60));
        }
        // The exporter leaves out what says nothing about an agent.
        _ => kept.retain(|at| spans[*at].is_work || spans[*at].call.is_some()),
    }
    u64::MAX
}

/// Moves a call or a part of a run into a trace of its own, as if a thread had started it that does
/// not know the trace.
fn lose_context(world: &mut World) {
    let can_be_lost = |span: &Made| {
        // Nothing tells other agents from runs if they do not name the conversation, or if the agent
        // of a run has no span either.
        let is_part = ["agent", "model", "tools"].contains(&&*span.name)
            || span.fields.iter().any(|(name, _)| name.ends_with(".id"));
        let is_spread = span.library == "gemini-cli";
        span.run.is_some() && !is_spread && (span.call.is_some() || is_part)
    };
    let all = 0..world.spans.len();
    let all: Vec<usize> = all.filter(|at| can_be_lost(&world.spans[*at])).collect();
    if all.is_empty() {
        return;
    }
    let lost = all[world.dice.below(all.len() as u64) as usize];
    world.traces += 1;
    (world.spans[lost].trace, world.spans[lost].parent) = (world.traces, None);
    // Every span comes after the one above it.
    for at in lost + 1..world.spans.len() {
        if let Some(parent) = world.spans[at].parent {
            world.spans[at].trace = world.spans[parent as usize].trace;
        }
    }
}

impl File {
    /// The export with only some of the traces.
    fn text(&self, has_trace: impl Fn(u64) -> bool) -> String {
        let mut lines = Vec::new();
        for (at, is_open) in &self.kept {
            let span = &self.world.spans[*at];
            if !has_trace(span.trace) {
                continue;
            }
            let field = |(name, value): &(&str, String)| json!({"key": name, "value": {"stringValue": value}});
            let ahead = if span.program == "app" { 0 } else { self.ahead };
            let time = |ms: u64| ((FIRST_MS + ahead + ms) * 1_000_000).to_string();
            let mut made = json!({
                "traceId": format!("{:032x}", span.trace),
                "spanId": format!("{:016x}", at + 1),
                "name": span.name,
                "kind": span.kind,
                "startTimeUnixNano": time(span.times.0),
                "endTimeUnixNano": if *is_open { "0".to_owned() } else { time(span.times.1) },
                "attributes": Vec::from_iter(span.fields.iter().map(field)),
            });
            if self.has_flags {
                made["flags"] = if span.is_remote { 0x301 } else { 0x101 }.into();
            }
            if let Some(parent) = span.parent {
                made["parentSpanId"] = format!("{:016x}", parent + 1).into();
            }
            let service = field(&("service.name", span.program.to_owned()));
            let scope = json!({"scope": {"name": span.library}, "spans": [made]});
            let resource = json!({"resource": {"attributes": [service]}, "scopeSpans": [scope]});
            lines.push(json!({"resourceSpans": [resource]}).to_string());
        }
        lines.join("\n")
    }

    /// The calls of the agents that the file shows, and when they began. Something that was a part
    /// of a call shows it as well, but not when it began.
    fn shown(&self) -> BTreeMap<usize, BTreeMap<usize, u64>> {
        let spans = &self.world.spans;
        let mut shown: BTreeMap<usize, BTreeMap<usize, u64>> = BTreeMap::new();
        for (at, _) in &self.kept {
            let way = iter::successors(Some(*at), |at| spans[*at].parent.map(|at| at as usize));
            for above in way {
                let Some(call) = spans[above].call else {
                    continue;
                };
                let (run, by) = self.world.calls[call];
                if by == By::Agent {
                    let is_of_run = above == *at && spans[above].run.is_some();
                    let start = if is_of_run {
                        spans[above].times.0
                    } else {
                        u64::MAX
                    };
                    let of_run = shown.entry(run).or_default();
                    let first = of_run.entry(call).or_insert(start);
                    *first = start.min(*first);
                }
            }
        }
        shown
    }

    fn made_before_the_stop(&self, run: usize) -> impl Iterator<Item = usize> + '_ {
        let own = move |span: &&Made| span.run == Some(run) && span.times.0 < self.stopped_at;
        let calls = self.world.spans.iter().filter(own);
        let calls = calls.filter_map(|span| span.call);
        calls.filter(|call| self.world.calls[*call].1 == By::Agent)
    }
}

/// When the calls of a run that counts began.
fn used(trace: &Trace) -> Option<Vec<u64>> {
    let times = trace.actions.as_ref().ok()?.times_ms.iter();
    Some(times.map(|(_, ms)| *ms as u64 - FIRST_MS).collect())
}

/// Reads the file and gives how many runs count, or says what is wrong.
fn check(file: &File, tools: &ToolMap) -> Result<usize, String> {
    let read = |text: &str| read_traces(text, tools, None);
    let whole = read(&file.text(|_| true));
    let traces = whole.as_deref().unwrap_or_default();
    let shown = file.shown();
    let spans = file.world.spans.iter();
    let at_time: HashMap<u64, usize> = spans
        .filter_map(|span| Some((span.times.0, span.call?)))
        .collect();
    let mut seen = HashSet::new();
    let used: Vec<_> = traces.iter().filter_map(used).collect();
    for times in &used {
        let own: Vec<usize> = times.iter().map(|time| at_time[time]).collect();
        let Some((run, _)) = own.first().map(|call| file.world.calls[*call]) else {
            return Err("a run without a call counts".to_owned());
        };
        if !seen.insert(run) {
            return Err(format!("the run {run} counts twice"));
        }
        let shown = shown.get(&run).cloned().unwrap_or_default();
        let mut expected = shown.clone();
        // A program that was stopped has made more calls than those that it could send.
        if file.stopped_at < u64::MAX && file.ends[run] == u64::MAX {
            for call in file.made_before_the_stop(run) {
                expected.entry(call).or_insert(u64::MAX);
            }
        }
        // Nothing shows that an agent went on after its end if all that it did then is lost.
        let is_in_time = |time: &u64| *time <= file.ends[run];
        if times.iter().all(is_in_time) {
            expected.retain(|_, time| is_in_time(time));
        }
        let mut expected: Vec<usize> = expected.keys().copied().collect();
        expected.sort_by_key(|call| shown.get(call));
        if own != expected {
            return Err(format!(
                "the run {run} has the calls {own:?} and not {expected:?}"
            ));
        }
    }
    if file.is_complete {
        let all: Vec<usize> = shown.keys().copied().collect();
        if used.len() != all.len() {
            let reasons = traces
                .iter()
                .filter_map(|trace| trace.actions.as_ref().err());
            let reasons: Vec<String> = reasons.map(ToString::to_string).collect();
            return Err(format!("the runs {all:?} are complete, but {reasons:?}"));
        }
        let calls = file.world.calls.iter();
        let of_others = calls.filter(|(_, by)| *by == By::Other).count();
        let [_, found @ .., _] = counts(traces);
        let expected = [of_others, 0];
        if !all.is_empty() && found != expected {
            return Err(format!(
                "{found:?} calls were left out and not {expected:?}"
            ));
        }
    }
    nothing_vanished(file, traces, read)?;
    Ok(used.len())
}

/// Every trace with work gives a run or is counted, also beside others. Those that name the same
/// conversation can be one run, so they count together.
fn nothing_vanished(
    file: &File,
    traces: &[Trace],
    read: impl Fn(&str) -> Result<Vec<Trace>, TraceError>,
) -> Result<(), String> {
    let spans = &file.world.spans;
    let mut named: HashMap<u64, &str> = HashMap::new();
    for span in spans {
        let conversation = span.fields.iter().find(|(name, _)| name.ends_with(".id"));
        let conversation = conversation.map(|(_, id)| if file.is_job { "job" } else { &**id });
        named.extend(conversation.map(|id| (span.trace, id)));
    }
    let together = |trace: u64| match named.get(&trace) {
        Some(conversation) => Err(*conversation),
        None => Ok(trace),
    };
    let mut at_work: HashMap<_, bool> = HashMap::new();
    for (at, _) in &file.kept {
        let span = &spans[*at];
        *at_work.entry(together(span.trace)).or_default() |= span.is_work;
    }
    // Runs, calls of others, calls of nobody and traces without a call.
    let mut expected = [0; 4];
    for (trace, has_work) in at_work {
        match read(&file.text(|other| together(other) == trace)) {
            Ok(traces) => {
                let counts = counts(&traces);
                expected
                    .iter_mut()
                    .zip(counts)
                    .for_each(|(sum, more)| *sum += more);
            }
            Err(TraceError::OnlyOthers {
                of_subagents,
                outside,
            }) => {
                expected[1] += of_subagents;
                expected[2] += outside;
            }
            Err(TraceError::NoToolSpans { .. }) => expected[3] += usize::from(has_work),
            Err(other) => return Err(format!("the trace {trace:?} is refused: {other}")),
        }
    }
    let found = counts(traces);
    let is_same = found[..3] == expected[..3] && found[3] >= expected[3];
    if is_same || (traces.is_empty() && expected[0] == 0) {
        return Ok(());
    }
    Err(format!(
        "found {found:?}, but its traces alone have {expected:?}"
    ))
}

fn counts(traces: &[Trace]) -> [usize; 4] {
    let sum = |part: fn(&Spans) -> usize| -> usize {
        traces
            .iter()
            .filter_map(|trace| trace.origin.spans.as_ref())
            .map(part)
            .sum()
    };
    [
        traces.len(),
        sum(|spans| spans.calls_of_subagents),
        sum(|spans| spans.calls_outside),
        sum(|spans| spans.traces_without_calls),
    ]
}

#[test]
fn a_run_counts_with_exactly_the_calls_that_its_agent_made() {
    let files = std::env::var("HALBRAND_RANDOM_FILES");
    let files: u64 = files.map_or(3000, |count| count.parse().unwrap());
    let tools: ToolMap = "[otel]\nx = \"other\"".parse().unwrap();
    let mut counted = 0;
    let mut wrong = Vec::new();
    for seed in 0..files {
        let file = make(seed);
        match check(&file, &tools) {
            Ok(runs) => counted += runs,
            Err(problem) => wrong.push(format!("{}: {problem}", file.about)),
        }
    }
    let few = &wrong[..wrong.len().min(10)];
    assert!(wrong.is_empty(), "{} of {files}: {few:#?}", wrong.len());
    // Reading nothing would be no error.
    assert!(counted as u64 > files / 2, "{counted}");
}
