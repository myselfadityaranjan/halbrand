"""The programs that are used as a library: Inspect, the OpenHands SDK and the AI SDK.

python3 run_lib.py inspect [scenario ...]      without names: all of them
"""

import os
import shutil
import sys
import time

from lab import HOME, Collector, Scene, agent, call, refused, say
from run_cli import LIMIT, VENVS, WHY

SCENARIOS = {"inspect": {}, "openhands": {}, "aisdk": {}}
MODEL_ERROR = "model error"


def main_run(ended="done", **more):
    return [{"agent": "main", "ended": ended, **more}]


def helper(key, system, *steps):
    return {"key": key, "system": system, "steps": list(steps)}


# --- Inspect ----------------------------------------------------------------------------------------------------

INSPECT = "0.3.299"
OLD, NEW = "percent / 10\n", "percent / 100\n"
SUBMIT = say("It works.", call("submit", answer="done"))
STEPS = [
    say(WHY[0], call("read_file", path="calc.py")),
    say(WHY[1], call("search", pattern="discount", limit=5)),
    say("The rules?", call("read_file", path="rules.md")),
    say(WHY[3], call("edit_file", path="calc.py", old=OLD, new=NEW)),
    say(WHY[4], call("run_tests", verbose=True)),
    say(WHY[5], call("read_file", path="calc.py")),
]
LONG = "\n".join(
    f"line {i}: the discount is given in percent of the price of an item in the shop"
    for i in range(12)
)


def inspect(name, agents, runs, kill=False, stop=9, complete=True, note="", timeout=120):
    scene = Scene("inspect", name, INSPECT, agents)
    env = {
        "FAKE_API_KEY": "dummy",
        "FAKE_BASE_URL": f"{scene.url}/v1",
        "SHOP": f"{HOME}/mcp_shop.py",
        "INSPECT_TRACE_FILE": f"{HOME}/logs/{scene.name}.trace",
        "XDG_DATA_HOME": f"{HOME}/homes/{scene.name}",
    }
    scene.run(
        [f"{VENVS}/inspect/bin/python", f"{HOME}/inspect_runs.py", name, scene.folder],
        env,
        kill=kill,
        stop=stop,
        timeout=timeout,
    )
    scene.truth(runs, complete=complete, note=note)


def inspect_scenarios():
    def add(name, agents, runs, **more):
        SCENARIOS["inspect"][name] = lambda: inspect(name, agents, runs, **more)

    def main(*steps, **more):
        return [agent("main", "TASK-MAIN", *steps, **more)]

    def some(*letters, **steps):
        return [agent(k.lower(), f"TASK-{k}", *steps.get(k, [*STEPS[:2], SUBMIT])) for k in letters]

    def runs_of(*letters, **ended):
        return [
            {"agent": k.lower(), "task": f"calc-{k.lower()}", "ended": ended.get(k, "done")}
            for k in letters
        ]

    add(
        "single",
        main(*STEPS, SUBMIT),
        main_run(),
        note="The third call fails, because there is no rules.md. The agent react ends with the tool submit.",
    )
    add("single_json", main(*STEPS, SUBMIT), main_run(), note="The same as JSON (log_format=json).")
    add(
        "parallel",
        main(
            say(
                "Three things at once.", *STEPS[0]["calls"], *STEPS[1]["calls"], *STEPS[2]["calls"]
            ),
            STEPS[3],
            STEPS[4],
            SUBMIT,
        ),
        main_run(),
    )
    add(
        "no_call",
        main(say("There is nothing to do.")),
        main_run("no call"),
        note="The agent react without the tool submit.",
    )
    add(
        "generate",
        main(say("There is nothing to do.")),
        main_run("no call"),
        note="The solver generate() instead of an agent.",
    )
    add(
        "builtin_tools",
        main(
            say(WHY[0], call("bash", cmd="cat /etc/hostname; ls /")),
            say("And in Python.", call("python", code="print(200 - 200 * 10 / 100)")),
            say("A command that fails.", call("bash", cmd="cat rules.md")),
            say(
                "A long one.",
                call("bash", cmd=f"cat > notes.txt <<'EOF'\n{LONG}\nEOF\nwc -l notes.txt"),
            ),
            SUBMIT,
        ),
        main_run(),
        note="bash() and python() of Inspect in its local sandbox. The last script is long, so the log keeps it as an attachment.",
    )
    four = some(
        "A",
        "B",
        "C",
        "D",
        B=[STEPS[0], SUBMIT],
        C=[say("Two at once.", *STEPS[0]["calls"], *STEPS[4]["calls"]), SUBMIT],
        D=[STEPS[0], LIMIT],
    )
    for name in ("samples", "samples_json"):
        add(
            name,
            four,
            runs_of("A", "B", "C", "D", D=MODEL_ERROR),
            complete=False,
            timeout=200,
            note="Four samples at the same time. The model answers 429 to the last one until Inspect gives up, so the evaluation ends with an error.",
        )
    broken = some("A", "B", "C", B=[STEPS[0], say("This breaks.", call("broken", text="x"))])
    add(
        "sample_error",
        broken,
        runs_of("A", "B", "C", B="tool error"),
        note="A tool raises an error of Python in the second sample. fail_on_error=False, so the others go on.",
    )
    add(
        "task_error",
        broken,
        runs_of("A", "B", "C", B="tool error", C="stopped"),
        complete=False,
        note="The same with the default, so the evaluation stops at the second of three samples and takes the third one along.",
    )
    add(
        "epochs",
        main(*STEPS[:2], SUBMIT),
        [{**main_run()[0], "epoch": 1}, {**main_run()[0], "epoch": 2}],
        note="One sample, twice (epochs=2). Both have the same three calls.",
    )
    add(
        "message_limit",
        main(*STEPS, SUBMIT),
        main_run("message limit"),
        complete=False,
        note="message_limit=6 stopped it.",
    )
    add("model_error", main(*STEPS[:2], LIMIT), main_run(MODEL_ERROR), complete=False)
    add(
        "stopped",
        [*some("A", "B"), agent("c", "TASK-C", *STEPS[:3], {"hang": True})],
        runs_of("A", "B", "C", C="stopped"),
        kill=True,
        stop=2,
        complete=False,
        note="SIGINT, as from Ctrl-C, in the third of three samples.",
    )
    add(
        "killed",
        [*some("A", "B"), agent("c", "TASK-C", *STEPS[:3], {"hang": True})],
        runs_of("A", "B", "C", C="killed"),
        kill=True,
        complete=False,
        note="SIGKILL in the third of three samples. Inspect writes a sample when it ends, so the third one is not in the file.",
    )
    asked = [
        STEPS[0],
        say(
            "I look it up.",
            call("search", pattern="percent"),
        ),
        say("I know.", call("submit", answer="Divide by 100")),
    ]
    add(
        "handoff",
        [
            helper("helper", "SYSTEM-HELPER", *asked),
            *main(
                STEPS[0],
                say("I hand over.", call("transfer_to_helper")),
                STEPS[3],
                STEPS[4],
                SUBMIT,
            ),
        ],
        main_run(helpers=["helper"]),
    )
    add(
        "subagent",
        [
            helper("helper", "SYSTEM-HELPER", *asked),
            *main(
                STEPS[0],
                say("I ask a helper.", call("helper", input="What do the rules say?")),
                STEPS[3],
                STEPS[4],
                SUBMIT,
            ),
        ],
        main_run(helpers=["helper"]),
        note="The helper is a tool (as_tool).",
    )
    # The coder comes first here, because its questions still hold the prompt of the planner.
    add(
        "workflow",
        [
            helper("coder", "SYSTEM-CODER", STEPS[3], STEPS[4], SUBMIT),
            helper(
                "planner",
                "SYSTEM-PLANNER",
                *STEPS[:2],
                say("I know.", call("submit", answer="Divide by 100")),
            ),
        ],
        [{"agent": "planner", "ended": "done"}, {"agent": "coder", "ended": "done"}],
        note="Two agents one after the other in one sample. As one run, the calls are those of both, in this order.",
    )
    add(
        "mcp",
        main(
            STEPS[0],
            say("What does it cost?", call("price", item="lamp")),
            say("And this?", call("price", item="table")),
            say("How many?", call("stock", item="chair", shop="main")),
            SUBMIT,
        ),
        main_run(),
        note="The second price fails, because the shop does not know the item.",
    )
    add(
        "mock_model",
        [],
        [
            {
                "calls": [
                    {"tool": "read_file", "arguments": {"path": "calc.py"}},
                    {"tool": "run_tests", "arguments": {"verbose": True}},
                    {"tool": "submit", "arguments": {"answer": "done"}},
                ],
                "ended": "done",
            }
        ],
        note="With mockllm/model, the scripted model that Inspect has itself.",
    )
    add(
        "eval_set",
        some("A", "B"),
        runs_of("A", "B"),
        note="eval_set() over two tasks: a folder with two logs and the files that Inspect puts beside them.",
    )


inspect_scenarios()


# --- OpenHands SDK ----------------------------------------------------------------------------------------------

OPENHANDS = "1.73.1"


def openhands_steps(repo=f"{HOME}/repo"):
    path = f"{repo}/calc.py"
    return [
        say(WHY[0], call("file_editor", command="view", path=path, summary="Read calc.py")),
        say(WHY[1], call("grep", pattern="discount", path=repo)),
        say(WHY[2], call("terminal", command="./run_tests.sh", summary="Run the tests")),
        say(
            WHY[3],
            call(
                "file_editor",
                command="str_replace",
                path=path,
                old_str="percent / 10\n",
                new_str="percent / 100\n",
            ),
        ),
        say(WHY[4], call("terminal", command="./run_tests.sh")),
        say(WHY[5], call("glob", pattern="**/*.md", path=repo)),
    ]


OH = openhands_steps()
FINISH = say(None, call("finish", message="The tests pass now."))


def openhands(name, agents, runs, kill=False, complete=True, note="", env=None):
    scene = Scene("openhands-sdk", name, OPENHANDS, agents)
    spans = f"{os.path.dirname(os.path.dirname(scene.folder))}/openhands-otel/{name}"
    shutil.rmtree(spans, ignore_errors=True)
    env = {
        "LLM_BASE_URL": f"{scene.url}/v1",
        "LITELLM_LOCAL_MODEL_COST_MAP": "True",
        "OTEL_EXPORTER_OTLP_TRACES_ENDPOINT": "http://127.0.0.1:4318/v1/traces",
        "OTEL_EXPORTER_OTLP_TRACES_PROTOCOL": "http/protobuf",
        "SHOP": f"{HOME}/mcp_shop.py",
        "HOME": f"{HOME}/homes/{scene.name}",
        "OPENHANDS_SUPPRESS_BANNER": "1",
        **(env or {}),
    }
    shutil.rmtree(env["HOME"], ignore_errors=True)
    os.makedirs(env["HOME"])
    with Collector(spans):
        scene.run(
            [f"{VENVS}/openhands/bin/python", f"{HOME}/openhands_runs.py", name, scene.folder],
            env,
            kill=kill,
        )
        time.sleep(1)
    scene.truth(runs, complete=complete, note=note)
    scene.also(
        "openhands-otel",
        "lmnr 0.7.67, started by the SDK because OTEL_EXPORTER_OTLP_TRACES_ENDPOINT is set",
    )


def openhands_scenarios():
    def add(name, agents, runs, **more):
        SCENARIOS["openhands"][name] = lambda: openhands(name, agents, runs, **more)

    def main(*steps):
        return [agent("main", "TASK-MAIN", *steps)]

    two = [agent("a", "TASK-A", *OH, FINISH), agent("b", "TASK-B", *OH[:3], FINISH)]
    both = [{"agent": "a", "ended": "done"}, {"agent": "b", "ended": "done"}]
    together = say("Three things at once.", *OH[0]["calls"], *OH[1]["calls"], *OH[2]["calls"])
    add("single", main(*OH, FINISH), main_run(), note="It ends with the tool finish.")
    add(
        "text_end",
        main(*OH[:3], say("I only looked.")),
        main_run(),
        note="It ends with a message instead of the tool finish.",
    )
    add(
        "confused",
        main(
            OH[0],
            say("No such tool.", refused(call("editor", path="x"))),
            say("A value is missing.", refused(call("file_editor", command="view"))),
            *OH[3:5],
            FINISH,
        ),
        main_run(),
        note="The second call names a tool that does not exist and the third one lacks `path`, so neither ran.",
    )
    add(
        "parallel",
        main(together, OH[3], OH[4], FINISH),
        main_run(),
        note="tool_concurrency_limit=4, so the calls of one answer run at the same time.",
    )
    add(
        "parallel_default",
        main(together, OH[3], OH[4], FINISH),
        main_run(),
        note="With the default, the calls of one answer run one after the other.",
    )
    add("no_call", main(say("There is nothing to do.")), main_run("no call"))
    add("two_runs", two, both)
    add("two_runs_same_time", two, both, note="Two threads in one process, in the same folder.")
    add(
        "two_turns",
        [
            agent("a", "TASK-A", *OH[:3], say("The percent is wrong.")),
            agent("b", "TASK-B", *OH[3:], FINISH),
        ],
        both,
        note="One conversation with two messages of the user. As one run, its calls are those of both turns.",
    )
    add(
        "limit",
        main(*OH, FINISH),
        main_run("iteration limit"),
        complete=False,
        note="max_iteration_per_run=3 stopped it.",
    )
    add("model_error", main(*OH[:2], LIMIT), main_run(MODEL_ERROR), complete=False)
    add(
        "killed",
        main(*OH[:3], {"hang": True}),
        main_run("killed"),
        kill=True,
        complete=False,
        env={"OTEL_BSP_SCHEDULE_DELAY": "200"},
    )
    add(
        "subagent",
        [
            *main(
                OH[0],
                say(
                    "I ask a helper.",
                    call(
                        "task",
                        prompt="What do the rules say? TASK-HELPER",
                        subagent_type="rules",
                        description="Read the rules",
                    ),
                ),
                OH[3],
                OH[4],
                FINISH,
            ),
            agent(
                "helper",
                "TASK-HELPER",
                say("I look.", call("terminal", command="cat docs/rules.md")),
                OH[1],
                say(None, call("finish", message="It must divide by 100.")),
            ),
        ],
        main_run(helpers=["helper"]),
    )
    add(
        "mcp",
        main(
            OH[0],
            say("What does it cost?", call("price", item="lamp")),
            say("And this?", call("price", item="table")),
            say("How many?", call("stock", item="chair", shop="main")),
            FINISH,
        ),
        main_run(),
        note="The second price fails, because the shop does not know the item.",
    )
    add(
        "job",
        [
            agent("a", "TASK-A", *OH, FINISH),
            agent("b", "TASK-B", *OH[:3], FINISH),
            agent("c", "TASK-C", OH[0], FINISH),
        ],
        [{"agent": k, "ended": "done"} for k in "abc"],
        note="Three conversations inside a span `evaluate` that our own program opened with Laminar.",
    )


openhands_scenarios()


# --- AI SDK -----------------------------------------------------------------------------------------------------

AISDK = "7.1.23"
JS = [
    say(WHY[0], call("readFile", path="calc.py")),
    say(WHY[1], call("search", pattern="discount", limit=5)),
    say("The rules?", call("readFile", path="rules.md")),
    say(WHY[3], call("editFile", path="calc.py", old=OLD, new=NEW)),
    say(WHY[4], call("runTests", verbose=True)),
    say(WHY[5], call("readFile", path="calc.py")),
    say("The tests pass now."),
]


def aisdk(name, agents, runs, kill=False, complete=True, note="", env=None):
    legacy = name.endswith("_legacy")
    scene = Scene(
        "ai-sdk",
        name,
        AISDK,
        agents,
        instrumentation=f"@ai-sdk/otel 1.0.214, {'LegacyOpenTelemetry' if legacy else 'OpenTelemetry'}",
    )
    shop = "mcp_shop_traced.py" if name == "mcp_traced_server" else "mcp_shop.py"
    env = {
        "MODEL_URL": f"{scene.url}/v1",
        "OTEL_EXPORTER_OTLP_ENDPOINT": "http://127.0.0.1:4318",
        "OTEL_EXPORTER_OTLP_PROTOCOL": "http/protobuf",
        "OTEL_TRACES_EXPORTER": "otlp",
        "OTEL_METRICS_EXPORTER": "none",
        "OTEL_LOGS_EXPORTER": "none",
        "SHOP": f"{HOME}/{shop}",
        "SHOP_PYTHON": f"{VENVS}/otel/bin/python",
        "SHOP_OTLP": "http://127.0.0.1:4318/v1/traces",
        **(env or {}),
    }
    with Collector(scene.folder):
        scene.run(
            [os.environ.get("NODE_PROGRAM", "node"), f"{HOME}/node/aisdk_runs.mjs", name],
            env,
            kill=kill,
        )
    scene.truth(runs, complete=complete, note=note)


def aisdk_scenarios():
    def add(name, agents, runs, **more):
        SCENARIOS["aisdk"][name] = lambda: aisdk(name, agents, runs, **more)

    def main(*steps):
        return [agent("main", "TASK-MAIN", *steps)]

    two = [agent("a", "TASK-A", *JS), agent("b", "TASK-B", *JS[:3], say("I only looked."))]
    both = [{"agent": "a", "ended": "done"}, {"agent": "b", "ended": "done"}]
    three = [*two, agent("c", "TASK-C", JS[4], say("They fail."))]
    together = say("Three things at once.", *JS[0]["calls"], *JS[1]["calls"], *JS[2]["calls"])
    asks = [
        *main(
            JS[0],
            say("I ask a helper.", call("askHelper", task="What do the rules say?")),
            JS[3],
            JS[4],
            say("Done."),
        ),
        helper("helper", "SYSTEM-HELPER", *JS[:2], say("Divide by 100.")),
    ]
    shop = main(
        JS[0],
        say("What does it cost?", call("price", item="lamp")),
        say("And this?", call("price", item="table")),
        say("How many?", call("stock", item="chair", shop="main")),
        say("Done."),
    )
    fails = "The third call fails, because there is no rules.md."
    add("single", main(*JS), main_run(), note=fails)
    add(
        "single_default",
        main(*JS),
        main_run(),
        note=fails
        + " generateText without any option for telemetry, so without a name of the agent.",
    )
    add(
        "single_no_inputs",
        main(*JS),
        main_run(),
        note=fails + " recordInputs and recordOutputs are false, so no arguments.",
    )
    add("single_legacy", main(*JS), main_run(), note=fails)
    add(
        "single_http_spans",
        main(*JS),
        main_run(),
        note=fails + " With getNodeAutoInstrumentations(), so with spans of HTTP requests.",
    )
    add("stream", main(*JS), main_run(), note=fails + " streamText.")
    add("stream_legacy", main(*JS), main_run(), note=fails + " streamText.")
    add("parallel", main(together, JS[3], JS[4], say("Done.")), main_run())
    add("parallel_legacy", main(together, JS[3], JS[4], say("Done.")), main_run())
    add("no_call", main(say("There is nothing to do.")), main_run("no call"))
    add(
        "invalid_call",
        main(
            JS[0],
            say("No such tool.", refused(call("editor", path="x"))),
            say("A value is missing.", refused(call("readFile", file="calc.py"))),
            JS[3],
            say("Done."),
        ),
        main_run(),
        note="The second call names a tool that does not exist and the third one lacks `path`, so neither ran.",
    )
    add("two_runs", two, both)
    add("two_runs_same_time", two, both)
    add("subagent", asks, main_run(helpers=["helper"]))
    add("subagent_legacy", asks, main_run(helpers=["helper"]))
    add(
        "workflow",
        [
            helper("planner", "SYSTEM-PLANNER", *JS[:2], say("Divide by 100.")),
            *main(JS[3], JS[4], say("Done.")),
        ],
        [{"agent": "planner", "ended": "done"}, {"agent": "main", "ended": "done"}],
        note="Two agents one after the other inside a span of our own program.",
    )
    add(
        "mcp",
        shop,
        main_run(),
        note="The second price fails, because the shop does not know the item.",
    )
    add(
        "mcp_traced_server",
        shop,
        main_run(),
        note="The server uses the package mcp 2.4.1 and sends its own spans to the same collector.",
    )
    add("model_error", main(*JS[:2], LIMIT), main_run(MODEL_ERROR), complete=False)
    add(
        "killed",
        main(*JS[:3], {"hang": True}),
        main_run("killed"),
        kill=True,
        complete=False,
        env={"OTEL_BSP_SCHEDULE_DELAY": "200"},
    )
    add(
        "job",
        three,
        [{"agent": k, "ended": "done"} for k in "abc"],
        note="Three runs inside a span `evaluate` of our own program.",
    )
    add(
        "job_legacy",
        three,
        [{"agent": k, "ended": "done"} for k in "abc"],
        note="Three runs inside a span `evaluate` of our own program.",
    )


aisdk_scenarios()


if __name__ == "__main__":
    program, names = sys.argv[1], sys.argv[2:]
    for name in names or SCENARIOS[program]:
        try:
            SCENARIOS[program][name]()
        except Exception as problem:
            print(f"!! {program} {name}: {type(problem).__name__}: {problem}", flush=True)
        sys.stdout.flush()
