"""The programs with a command line: mini-swe-agent, SWE-agent, Codex, Gemini CLI, OpenCode.

python3 run_cli.py mini2 [scenario ...]      without names: all of them
"""

import glob
import json
import os
import shutil
import subprocess
import sys
import threading
import time

from lab import HOME, Collector, Scene, agent, call, refused, say

VENVS, NODE = f"{HOME}/venvs", f"{HOME}/node/node_modules/.bin"
FIX = "sed -i 's#percent / 10$#percent / 100#' calc.py"
TASK = "The function discount in calc.py is wrong. Repair it so that ./run_tests.sh passes."
SHELL = [
    "cat calc.py",
    "grep -rn discount . --include='*.py'",
    "./run_tests.sh",
    FIX,
    "./run_tests.sh",
    "git diff --stat",
]
WHY = [
    "I read the file first.",
    "Where is it used?",
    "Let me see the failure.",
    "The percent is divided by 10.",
    "Now the tests again.",
    "One last look.",
]
LIMIT = {"error": 429}
SCENARIOS = {}


def scenario(program):
    def keep(function):
        SCENARIOS.setdefault(program, {})[function.__name__.split("_", 1)[1]] = function
        return function

    return keep


# --- mini-swe-agent ---------------------------------------------------------------------------------------------

DONE = "echo COMPLETE_TASK_AND_SUBMIT_FINAL_OUTPUT"
MINI = {"mini2": ("mini-swe-agent-2", "2.4.7"), "mini3": ("mini-swe-agent-3", "3.1.0")}


def bash(command):
    return call("bash", command=command)


def bash_steps(commands=SHELL):
    return [say(why, bash(c)) for why, c in zip(WHY, commands)] + [say("It works.", bash(DONE))]


def mini_env(scene):
    return {
        "MSWEA_CONFIGURED": "true",
        "MSWEA_GLOBAL_CONFIG_DIR": f"{HOME}/homes/{scene.name}",
        "MSWEA_COST_TRACKING": "ignore_errors",
        "LITELLM_LOCAL_MODEL_COST_MAP": "True",
        "MSWEA_MODEL_RETRY_STOP_AFTER_ATTEMPT": "2",
        "MSWEA_SILENT_STARTUP": "1",
        "OPENAI_API_KEY": "dummy",
    }


def mini(
    which,
    name,
    steps,
    ended="done",
    more=(),
    config="mini.yaml",
    kill=False,
    note="",
    complete=True,
    **agent_options,
):
    program, version = MINI[which]
    scene = Scene(program, name, version, [agent("main", "TASK-MAIN", *steps, **agent_options)])
    settings = [
        config,
        f"model.model_kwargs.api_base={scene.url}/v1",
        *(["model.context_window=200000"] if which == "mini3" else []),
        *more,
    ]
    command = [
        f"{VENVS}/{which}/bin/mini",
        "-y",
        "-t",
        f"{TASK} TASK-MAIN",
        "-m",
        "openai/scripted-model",
        "--exit-immediately",
        "-o",
        f"{scene.folder}/run.traj.json",
    ]
    for setting in settings:
        command += (
            ["--model-class", setting[6:]] if setting.startswith("class=") else ["-c", setting]
        )
    scene.run(command, mini_env(scene), kill=kill)
    scene.truth([{"agent": "main", "ended": ended}], sequential=True, note=note, complete=complete)


def mini_scenarios(which):
    def add(name):
        def keep(function):
            SCENARIOS.setdefault(which, {})[name] = function

        return keep

    add("single")(
        lambda: mini(which, "single", bash_steps(), note="The last call submits the work.")
    )
    add("parallel")(
        lambda: mini(
            which,
            "parallel",
            [
                say(
                    "Three things at once.",
                    bash("cat calc.py"),
                    bash("cat test_calc.py"),
                    bash("./run_tests.sh"),
                ),
                say(WHY[3], bash(FIX)),
                say(WHY[4], bash("./run_tests.sh")),
                say("It works.", bash(DONE)),
            ],
            note="It runs calls of one answer one after the other, in the order of the answer.",
        )
    )
    add("no_call")(
        lambda: mini(
            which,
            "no_call",
            [say("There is nothing to do.")],
            ended="no call",
            by="count",
            note="It asks three times for a call and then gives up.",
        )
    )
    add("format_error")(
        lambda: mini(
            which,
            "format_error",
            [
                say(WHY[0], bash("cat calc.py")),
                say("I forget to call a tool."),
                say("Now a tool that does not exist.", refused(call("python", code="1"))),
                say(WHY[3], bash(FIX)),
                say("Done.", bash(DONE)),
            ],
            by="count",
            note="The second answer has no call and the third one names a tool that does not exist, so nothing ran for them.",
        )
    )
    add("model_error")(
        lambda: mini(
            which,
            "model_error",
            [say(WHY[0], bash(SHELL[0])), say(WHY[1], bash(SHELL[1])), LIMIT],
            ended="model error",
            complete=False,
        )
    )
    add("model_error_first")(
        lambda: mini(
            which,
            "model_error_first",
            [{"error": 500, "message": "The server had an error"}],
            ended="model error",
            complete=False,
            note="The first question already fails.",
        )
    )
    add("killed")(
        lambda: mini(
            which,
            "killed",
            [*bash_steps()[:3], {"hang": True}],
            ended="killed",
            kill=True,
            complete=False,
        )
    )
    add("limit")(
        lambda: mini(
            which,
            "limit",
            bash_steps(),
            ended="step limit",
            more=["agent.step_limit=3"],
            complete=False,
            note="Its own limit of three steps stopped it.",
        )
    )
    add("responses_api")(
        lambda: mini(
            which,
            "responses_api",
            bash_steps(),
            more=["class=litellm_response"],
            note="The same with the class litellm_response, which asks over the responses API.",
        )
    )
    texts = [
        say(f"{why}\n\n```mswea_bash_command\n{c}\n```", meant=[bash(c)])
        for why, c in zip([*WHY, "It works."], [*SHELL, DONE])
    ]
    add("textbased")(
        lambda: mini(
            which,
            "textbased",
            texts,
            config="mini_textbased.yaml",
            more=["class=litellm_textbased"],
            by="count",
            note="The model writes its commands into the text, as the configuration mini_textbased.yaml asks it to.",
        )
    )

    def batch():
        program, version = MINI[which]
        keys = ["a", "b", "c"]
        agents = [
            agent("a", "TASK-A", *bash_steps()),
            agent("b", "TASK-B", *bash_steps(SHELL[:3])),
            agent("c", "TASK-C", say(WHY[0], bash(SHELL[0])), LIMIT),
        ]
        scene = Scene(program, "batch", version, agents)
        data = f"{HOME}/data/{which}"
        os.makedirs(data, exist_ok=True)
        with open(f"{data}/test.jsonl", "w") as out:
            for key in keys:
                out.write(
                    json.dumps(
                        {
                            "instance_id": f"shop__calc-{key}",
                            "problem_statement": f"{TASK} TASK-{key.upper()}",
                        }
                    )
                    + "\n"
                )
        command = [
            f"{VENVS}/{which}/bin/mini-extra",
            "swebench",
            "--subset",
            data,
            "--split",
            "test",
            "-m",
            "openai/scripted-model",
            "-w",
            "1",
            "-o",
            f"{scene.folder}/run",
            "--environment-class",
            "local",
            "-c",
            "swebench.yaml",
            "-c",
            f"environment.cwd={scene.repo}",
            "-c",
            f"model.model_kwargs.api_base={scene.url}/v1",
        ]
        command += ["-c", "model.context_window=200000"] if which == "mini3" else []
        scene.run(command, mini_env(scene), timeout=240)
        scene.truth(
            [
                {"agent": "a", "task": "shop__calc-a", "ended": "done"},
                {"agent": "b", "task": "shop__calc-b", "ended": "done"},
                {"agent": "c", "task": "shop__calc-c", "ended": "model error"},
            ],
            sequential=True,
            note="mini-extra swebench over three tasks of our own, with the local environment instead of Docker.",
        )

    add("batch")(batch)
    if which == "mini3":
        add("compact")(
            lambda: mini(
                which,
                "compact",
                [
                    *bash_steps()[:2],
                    say(WHY[2], bash(SHELL[2]), tokens=195000),
                    say("Summary: discount divides by 10 and must divide by 100."),
                    say(WHY[3], bash(FIX)),
                    say(WHY[4], bash("./run_tests.sh")),
                    say("It works.", bash(DONE)),
                ],
                by="count",
                note="The context is full after three calls, so it asks for a summary and goes on with it.",
            )
        )


mini_scenarios("mini2")
mini_scenarios("mini3")


# --- SWE-agent --------------------------------------------------------------------------------------------------


def swe(name, steps, ended="done", more=(), kill=False, complete=True, note="", **agent_options):
    scene = Scene("swe-agent", name, "1.1.0", [agent("main", "TASK-MAIN", *steps, **agent_options)])
    home = f"{HOME}/src/SWE-agent"
    command = [
        f"{VENVS}/swe/bin/sweagent",
        "run",
        "--config",
        f"{home}/config/default.yaml",
        "--agent.model.name=openai/scripted-model",
        f"--agent.model.api_base={scene.url}/v1",
        "--agent.model.api_key=dummy",
        "--agent.model.per_instance_cost_limit=0",
        "--agent.model.total_cost_limit=0",
        "--agent.model.max_input_tokens=0",
        "--agent.model.retry.retries=2",
        "--agent.model.retry.min_wait=1",
        "--agent.model.retry.max_wait=2",
        "--env.deployment.type=local",
        f"--env.repo.path={scene.repo}",
        f"--problem_statement.text={TASK} TASK-MAIN",
        "--problem_statement.id=calc-1",
        f"--output_dir={scene.folder}/run",
        *more,
    ]
    # In its local mode, SWE-agent copies the repository and its tools to these places and expects them to be free.
    subprocess.run(
        ["sudo", "-n", "rm", "-rf", "/repo", "/root/tools", "/root/model.patch", "/root/state.json"]
    )
    env = {
        "PATH": f"{VENVS}/swe/bin:{os.environ['PATH']}",
        "LITELLM_LOCAL_MODEL_COST_MAP": "True",
        "VIRTUAL_ENV": f"{VENVS}/swe",
    }
    scene.run(
        [
            "sudo",
            "-n",
            "env",
            *[f"{k}={v}" for k, v in {**env, "HOME": "/root", "TOOL_LOG": scene.tool_log}.items()],
            *command,
        ],
        cwd="/",
        timeout=300,
        kill=kill,
    )  # its local deployment expects to begin in /
    subprocess.run(["sudo", "-n", "chown", "-R", f"{os.getuid()}", scene.folder])
    scene.truth([{"agent": "main", "ended": ended}], sequential=True, note=note, complete=complete)


VIEW = call("str_replace_editor", command="view", path="/repo/calc.py")
EDIT = call(
    "str_replace_editor",
    command="str_replace",
    path="/repo/calc.py",
    old_str="percent / 10\n",
    new_str="percent / 100\n",
)
SWE_STEPS = [
    say(WHY[0], VIEW),
    say(WHY[1], bash("cd /repo && " + SHELL[1])),
    say(WHY[2], bash("cd /repo && ./run_tests.sh")),
    say(WHY[3], EDIT),
    say(WHY[4], bash("cd /repo && ./run_tests.sh")),
    say(WHY[5], bash("cd /repo && git diff --stat")),
]
SUBMIT = [say("It works.", call("submit")), say("I am sure.", call("submit"))]


@scenario("swe")
def swe_single():
    swe(
        "single",
        SWE_STEPS + SUBMIT,
        note="The first submit shows a review and the second one ends the run.",
    )


@scenario("swe")
def swe_no_call():
    swe(
        "no_call",
        [say("There is nothing to do.")],
        ended="no call",
        by="count",
        note="It asks again a few times and then gives up.",
    )


@scenario("swe")
def swe_two_calls():
    swe(
        "two_calls",
        [
            say("Two things at once.", refused(VIEW), refused(bash("cd /repo && ls"))),
            *SWE_STEPS[2:5],
            *SUBMIT,
        ],
        by="count",
        note="SWE-agent takes one call in an answer. Neither call of the first answer ran, and it asked the model again.",
    )


@scenario("swe")
def swe_model_error():
    swe("model_error", [*SWE_STEPS[:2], LIMIT], ended="model error", complete=False)


@scenario("swe")
def swe_killed():
    swe("killed", [*SWE_STEPS[:3], {"hang": True}], ended="killed", kill=True, complete=False)


@scenario("swe")
def swe_limit():
    swe(
        "limit",
        [*SWE_STEPS[:3], say(WHY[3], refused(EDIT))],
        ended="call limit",
        more=["--agent.model.per_instance_call_limit=3"],
        complete=False,
        note="Its own limit of three questions stopped it. The model answered a fourth time, but the call in that answer did not run.",
    )


# --- Codex ------------------------------------------------------------------------------------------------------

PATCH = (
    "*** Begin Patch\n*** Update File: calc.py\n@@\n def discount(price, percent):\n-    return price - price * percent / 10\n"
    "+    return price - price * percent / 100\n*** End Patch\n"
)
CODEX = "0.180.0"
CODEX_SPANS = "its own spans, from [otel] in config.toml"


def cmd(command):
    return call("exec_command", cmd=command)


CODEX_STEPS = [
    say(WHY[0], cmd("cat calc.py")),
    say(WHY[1], cmd("rg -n discount || grep -rn discount .")),
    say(WHY[2], cmd("./run_tests.sh")),
    say(WHY[3], call("apply_patch", _input=PATCH)),
    say(WHY[4], cmd("./run_tests.sh")),
    say(WHY[5], cmd("git diff --stat")),
    say("The tests pass now."),
]


def js(code, *inside):
    return {**call("exec", _input=code), "inside": list(inside)}


def codex_home(scene, more=""):
    home = f"{HOME}/homes/{scene.name}"
    shutil.rmtree(home, ignore_errors=True)
    os.makedirs(home)
    with open(f"{home}/config.toml", "w") as out:
        out.write(f"""model_provider = "fake"
check_for_update_on_startup = false
approval_policy = "never"
sandbox_mode = "danger-full-access"

[model_providers.fake]
name = "fake"
base_url = "{scene.url}/v1"
env_key = "FAKE_KEY"
wire_api = "responses"
request_max_retries = 1
stream_max_retries = 1

[analytics]
enabled = false

[feedback]
enabled = false

[history]
persistence = "none"

[otel]
environment = "test"
metrics_exporter = "none"
trace_exporter = {{ otlp-http = {{ endpoint = "http://127.0.0.1:4318/v1/traces", protocol = "binary" }} }}
{more}
""")
    return home


def codex_command(prompt, model="gpt-5.5", resume=False):
    return [
        f"{NODE}/codex",
        "exec",
        "--skip-git-repo-check",
        "--dangerously-bypass-approvals-and-sandbox",
        "-m",
        model,
        *(["resume", "--last"] if resume else []),
        prompt,
    ]


def codex(
    name,
    agents,
    runs,
    prompts=(f"{TASK} TASK-MAIN",),
    model="gpt-5.5",
    more="",
    kill=False,
    at_once=False,
    resume=False,
    complete=True,
    note="",
    signals=("traces",),
    stop=9,
    wrap=None,
):
    scene = Scene("codex", name, CODEX, agents)
    home = codex_home(scene, more)
    env = {"CODEX_HOME": home, "HOME": home, "FAKE_KEY": "dummy"}
    env.update({"OTEL_BSP_SCHEDULE_DELAY": "200"} if kill else {})
    spans = f"{os.path.dirname(os.path.dirname(scene.folder))}/codex-otel/{name}"
    shutil.rmtree(spans, ignore_errors=True)
    with Collector(spans, signals):
        if wrap:
            scene.run(
                [
                    f"{VENVS}/otel/bin/python",
                    f"{HOME}/job.py",
                    *wrap,
                    json.dumps([codex_command(p, model) for p in prompts]),
                ],
                env,
                timeout=300,
            )
        elif at_once:
            threads = [
                threading.Thread(target=scene.run, args=(codex_command(p, model), env))
                for p in prompts
            ]
            [t.start() for t in threads]
            [t.join() for t in threads]
        else:
            for number, prompt in enumerate(prompts):
                scene.run(
                    codex_command(prompt, model, resume and number > 0), env, kill=kill, stop=stop
                )
        time.sleep(1)
    if os.path.isdir(f"{env['CODEX_HOME']}/sessions"):
        shutil.copytree(f"{env['CODEX_HOME']}/sessions", f"{scene.folder}/sessions")
    scene.truth(runs, complete=complete, note=note)
    scene.also("codex-otel", CODEX_SPANS)


def main_run(ended="done", **more):
    return [{"agent": "main", "ended": ended, **more}]


@scenario("codex")
def codex_single():
    codex("single", [agent("main", "TASK-MAIN", *CODEX_STEPS)], main_run())


@scenario("codex")
def codex_single_all_signals():
    codex(
        "single_all_signals",
        [agent("main", "TASK-MAIN", *CODEX_STEPS)],
        main_run(),
        signals=("traces", "logs"),
        more='log_user_prompt = true\nexporter = { otlp-http = { endpoint = "http://127.0.0.1:4318/v1/logs", protocol = "binary" } }',
        note="Spans and log events in one file. The log events hold the arguments.",
    )


@scenario("codex")
def codex_parallel():
    codex(
        "parallel",
        [
            agent(
                "main",
                "TASK-MAIN",
                say(
                    "Three things at once.",
                    cmd("cat calc.py"),
                    cmd("cat test_calc.py"),
                    cmd("./run_tests.sh"),
                ),
                CODEX_STEPS[3],
                CODEX_STEPS[4],
                say("Done."),
            )
        ],
        main_run(),
    )


@scenario("codex")
def codex_no_call():
    codex(
        "no_call", [agent("main", "TASK-MAIN", say("There is nothing to do."))], main_run("no call")
    )


@scenario("codex")
def codex_two_runs():
    codex(
        "two_runs",
        [
            agent("a", "TASK-A", *CODEX_STEPS),
            agent("b", "TASK-B", *CODEX_STEPS[:3], say("I only looked.")),
        ],
        [{"agent": "a", "ended": "done"}, {"agent": "b", "ended": "done"}],
        prompts=(f"{TASK} TASK-A", "Look at calc.py. TASK-B"),
        note="Two calls of codex exec, one after the other, so two processes and two sessions.",
    )


@scenario("codex")
def codex_two_runs_same_time():
    codex(
        "two_runs_same_time",
        [
            agent("a", "TASK-A", *CODEX_STEPS),
            agent("b", "TASK-B", *CODEX_STEPS[:3], say("I only looked.")),
        ],
        [{"agent": "a", "ended": "done"}, {"agent": "b", "ended": "done"}],
        prompts=(f"{TASK} TASK-A", "Look at calc.py. TASK-B"),
        at_once=True,
        note="Two processes at the same time in the same folder and with the same CODEX_HOME.",
    )


@scenario("codex")
def codex_two_turns():
    codex(
        "two_turns",
        [
            agent("a", "TASK-A", *CODEX_STEPS[:3], say("The percent is wrong.")),
            agent("b", "TASK-B", *CODEX_STEPS[3:]),
        ],
        [{"agent": "a", "ended": "done"}, {"agent": "b", "ended": "done"}],
        prompts=("What is wrong in calc.py? TASK-A", "Repair it. TASK-B"),
        resume=True,
        note="One session of two turns: the second call is codex exec resume --last. As one run, its calls are those of both turns.",
    )


@scenario("codex")
def codex_job():
    codex(
        "job",
        [
            agent(k, f"TASK-{k.upper()}", *steps)
            for k, steps in (
                ("a", CODEX_STEPS),
                ("b", CODEX_STEPS[2:]),
                ("c", CODEX_STEPS[:2] + CODEX_STEPS[6:]),
            )
        ],
        [{"agent": k, "ended": "done"} for k in "abc"],
        prompts=[f"{TASK} TASK-{k}" for k in "ABC"],
        wrap=("evaluate",),
        note="Our own program has a span and starts codex exec three times below it, with TRACEPARENT.",
    )


@scenario("codex")
def codex_mcp():
    shop = f'[mcp_servers.shop]\ncommand = "python3"\nargs = ["{HOME}/mcp_shop.py"]\nenv = {{ TOOL_LOG = "{HOME}/logs/codex-mcp.tools" }}'
    codex(
        "mcp",
        [
            agent(
                "main",
                "TASK-MAIN",
                say(WHY[0], cmd("cat calc.py")),
                say("What does it cost?", call("price", _namespace="mcp__shop", item="lamp")),
                say("And this?", call("price", _namespace="mcp__shop", item="table")),
                say("How many?", call("stock", _namespace="mcp__shop", item="chair", shop="main")),
                say("Done."),
            )
        ],
        main_run(),
        more=shop,
        note="The second price fails, because the shop does not know the item.",
    )


@scenario("codex")
def codex_subagent():
    v1 = "multi_agent_v1"
    helper = agent(
        "helper",
        "TASK-HELPER",
        say("I look.", cmd("cat docs/rules.md")),
        say("And here.", cmd("grep -n percent calc.py")),
        say("It must divide by 100."),
    )
    codex(
        "subagent",
        [
            agent(
                "main",
                "TASK-MAIN",
                say(WHY[0], cmd("cat calc.py")),
                say(
                    "I ask a helper.",
                    call(
                        "spawn_agent", _namespace=v1, message="What do the rules say? TASK-HELPER"
                    ),
                ),
                say(
                    "I wait.",
                    call(
                        "wait_agent", _namespace=v1, targets=["${json:agent_id}"], timeout_ms=30000
                    ),
                ),
                say(WHY[3], call("apply_patch", _input=PATCH)),
                say(WHY[4], cmd("./run_tests.sh")),
                say("Done."),
            ),
            helper,
        ],
        main_run(helpers=["helper"]),
    )


@scenario("codex")
def codex_model_error():
    codex(
        "model_error",
        [agent("main", "TASK-MAIN", *CODEX_STEPS[:2], LIMIT)],
        main_run("model error"),
        complete=False,
    )


@scenario("codex")
def codex_model_error_500():
    codex(
        "model_error_500",
        [
            agent(
                "main",
                "TASK-MAIN",
                *CODEX_STEPS[:2],
                {"error": 500, "message": "The server had an error"},
            )
        ],
        main_run("model error"),
        complete=False,
    )


@scenario("codex")
def codex_killed():
    codex(
        "killed",
        [agent("main", "TASK-MAIN", *CODEX_STEPS[:3], {"hang": True})],
        main_run("killed"),
        kill=True,
        complete=False,
    )


@scenario("codex")
def codex_interrupted():
    codex(
        "interrupted",
        [agent("main", "TASK-MAIN", *CODEX_STEPS[:3], {"hang": True})],
        main_run("interrupted"),
        kill=True,
        stop=2,
        complete=False,
        note="The process gets SIGINT, as from Ctrl-C.",
    )


@scenario("codex")
def codex_compact():
    codex(
        "compact",
        [
            agent(
                "main",
                "TASK-MAIN",
                *CODEX_STEPS[:2],
                {**CODEX_STEPS[2], "tokens": 260000},
                say("Summary: discount divides by 10 and must divide by 100."),
                *CODEX_STEPS[3:],
                by="count",
            )
        ],
        main_run(),
        note="The context is full after three calls, so Codex asks for a summary and goes on with it.",
    )


READ = js(
    'const r = await tools.exec_command({cmd: "cat calc.py"});\ntext(r.output);\n',
    cmd("cat calc.py"),
)
CODE_STEPS = [
    say(WHY[0], READ),
    say(
        "Search and tests in one go.",
        js(
            'const [a, b] = await Promise.all([\n  tools.exec_command({cmd: "grep -rn discount ."}),\n  tools.exec_command({cmd: "./run_tests.sh"}),\n]);\ntext(a.output);\ntext(b.output);\n',
            cmd("grep -rn discount ."),
            cmd("./run_tests.sh"),
        ),
    ),
    say(
        WHY[3],
        js(
            f"text(await tools.apply_patch({json.dumps(PATCH)}));\n",
            call("apply_patch", _input=PATCH),
        ),
    ),
    say(
        WHY[4],
        js(
            'text((await tools.exec_command({cmd: "./run_tests.sh"})).output);\n',
            cmd("./run_tests.sh"),
        ),
    ),
    say("The tests pass now."),
]


@scenario("codex")
def codex_code_mode():
    codex(
        "code_mode",
        [agent("main", "TASK-MAIN", *CODE_STEPS)],
        main_run(),
        model="gpt-6.2-sol",
        note="With its newer models, Codex offers the tool `exec`, whose input is JavaScript that calls the other tools. `inside` says which ones it called.",
    )


@scenario("codex")
def codex_code_mode_subagent():
    helper = agent(
        "helper",
        "TASK-HELPER",
        say(
            "I look.",
            js(
                'text((await tools.exec_command({cmd: "cat docs/rules.md"})).output);\n',
                cmd("cat docs/rules.md"),
            ),
        ),
        say("It must divide by 100."),
    )
    codex(
        "code_mode_subagent",
        [
            agent(
                "main",
                "TASK-MAIN",
                CODE_STEPS[0],
                say(
                    "I ask a helper.",
                    call(
                        "spawn_agent",
                        _namespace="collaboration",
                        task_name="rules",
                        message="What do the rules say? TASK-HELPER",
                        fork_turns="none",
                    ),
                ),
                say("I wait.", call("wait_agent", _namespace="collaboration", timeout_ms=30000)),
                *CODE_STEPS[2:],
            ),
            helper,
        ],
        main_run(helpers=["helper"]),
        model="gpt-6.2-sol",
        note="The second version of the helpers of Codex.",
    )


# --- Gemini CLI -------------------------------------------------------------------------------------------------

GEMINI = "0.74.1"


def gemini_steps(repo=f"{HOME}/repo"):
    path = f"{repo}/calc.py"
    return [
        say(WHY[0], call("read_file", file_path=path)),
        say(WHY[1], call("grep_search", pattern="discount")),
        say(
            WHY[2], call("run_shell_command", command="./run_tests.sh", description="Run the tests")
        ),
        say(
            WHY[3],
            call(
                "replace",
                file_path=path,
                instruction="Divide by 100",
                old_string="percent / 10\n",
                new_string="percent / 100\n",
            ),
        ),
        say(
            WHY[4], call("run_shell_command", command="./run_tests.sh", description="Run the tests")
        ),
        say(WHY[5], call("list_directory", dir_path=repo)),
        say("The tests pass now."),
    ]


def gemini(
    name,
    agents,
    runs,
    prompts=(f"{TASK} TASK-MAIN",),
    telemetry=None,
    settings=None,
    kill=False,
    at_once=False,
    complete=True,
    note="",
    signals=("traces",),
    collector=True,
    env=None,
    wrap=None,
):
    scene = Scene(
        "gemini-cli",
        name,
        GEMINI,
        agents,
        side="A title",
        instrumentation="its own spans, with the settings in `telemetry`",
    )
    home = f"{HOME}/homes/{scene.name}"
    shutil.rmtree(home, ignore_errors=True)
    os.makedirs(f"{home}/.gemini")
    settings = {
        "telemetry": telemetry
        or {
            "enabled": True,
            "target": "local",
            "traces": True,
            "otlpEndpoint": "http://127.0.0.1:4318",
            "otlpProtocol": "http",
        },
        "privacy": {"usageStatisticsEnabled": False},
        "general": {"enableAutoUpdate": False, "enableAutoUpdateNotification": False},
        "security": {"folderTrust": {"enabled": False}, "auth": {"selectedType": "gemini-api-key"}},
        **(settings or {}),
    }
    with open(f"{home}/.gemini/settings.json", "w") as out:
        json.dump(settings, out, indent=1)
    env = {
        "HOME": home,
        "GEMINI_API_KEY": "dummy",
        "GOOGLE_GEMINI_BASE_URL": scene.url,
        "GEMINI_CLI_TRUST_WORKSPACE": "true",
        **(env or {}),
    }

    def go():
        commands = [
            [f"{NODE}/gemini", "-m", "gemini-2.5-pro", "--approval-mode", "yolo", "-p", p]
            for p in prompts
        ]
        if wrap:
            scene.run(
                [f"{VENVS}/otel/bin/python", f"{HOME}/job.py", wrap, json.dumps(commands)],
                env,
                timeout=300,
            )
        elif at_once:
            threads = [threading.Thread(target=scene.run, args=(c, env)) for c in commands]
            [t.start() for t in threads]
            [t.join() for t in threads]
        else:
            for c in commands:
                scene.run(c, env, kill=kill)
        time.sleep(1)

    if collector:
        with Collector(scene.folder, signals):
            go()
    else:
        go()
        shutil.copy(f"{home}/telemetry.log", f"{scene.folder}/telemetry.log")
    chats = glob.glob(f"{home}/.gemini/tmp/*/chats")
    if chats:
        shutil.copytree(chats[0], f"{scene.evidence}/chats")
    scene.truth(runs, complete=complete, note=note)


@scenario("gemini")
def gemini_single():
    gemini("single", [agent("main", "TASK-MAIN", *gemini_steps())], main_run())


@scenario("gemini")
def gemini_single_default():
    gemini(
        "single_default",
        [agent("main", "TASK-MAIN", *gemini_steps())],
        main_run(),
        telemetry={
            "enabled": True,
            "target": "local",
            "otlpEndpoint": "http://127.0.0.1:4318",
            "otlpProtocol": "http",
        },
        note="Without the setting `traces`, which is off by default.",
    )


@scenario("gemini")
def gemini_single_all_signals():
    gemini(
        "single_all_signals",
        [agent("main", "TASK-MAIN", *gemini_steps())],
        main_run(),
        signals=("traces", "logs", "metrics"),
        note="Spans, log events and metrics in one file.",
    )


@scenario("gemini")
def gemini_outfile():
    log = f"{HOME}/homes/gemini-cli-outfile/telemetry.log"
    gemini(
        "outfile",
        [agent("main", "TASK-MAIN", *gemini_steps())],
        main_run(),
        collector=False,
        telemetry={"enabled": True, "target": "local", "traces": True, "outfile": log},
        note="The file that Gemini CLI writes itself with `telemetry.outfile`. It is no OTLP.",
    )


@scenario("gemini")
def gemini_parallel():
    s = gemini_steps()
    gemini(
        "parallel",
        [
            agent(
                "main",
                "TASK-MAIN",
                say("Three things at once.", *s[0]["calls"], *s[1]["calls"], *s[2]["calls"]),
                s[3],
                s[4],
                say("Done."),
            )
        ],
        main_run(),
    )


@scenario("gemini")
def gemini_no_call():
    gemini(
        "no_call", [agent("main", "TASK-MAIN", say("There is nothing to do."))], main_run("no call")
    )


@scenario("gemini")
def gemini_two_runs():
    s = gemini_steps()
    gemini(
        "two_runs",
        [agent("a", "TASK-A", *s), agent("b", "TASK-B", *s[:3], say("I only looked."))],
        [{"agent": "a", "ended": "done"}, {"agent": "b", "ended": "done"}],
        prompts=(f"{TASK} TASK-A", "Look at calc.py. TASK-B"),
        note="Two processes, one after the other.",
    )


@scenario("gemini")
def gemini_two_runs_same_time():
    s = gemini_steps()
    gemini(
        "two_runs_same_time",
        [agent("a", "TASK-A", *s), agent("b", "TASK-B", *s[:3], say("I only looked."))],
        [{"agent": "a", "ended": "done"}, {"agent": "b", "ended": "done"}],
        prompts=(f"{TASK} TASK-A", "Look at calc.py. TASK-B"),
        at_once=True,
        note="Two processes at the same time.",
    )


@scenario("gemini")
def gemini_job():
    s = gemini_steps()
    gemini(
        "job",
        [
            agent("a", "TASK-A", *s),
            agent("b", "TASK-B", *s[:3], say("I only looked.")),
            agent("c", "TASK-C", s[0], say("I only looked.")),
        ],
        [{"agent": k, "ended": "done"} for k in "abc"],
        prompts=[f"{TASK} TASK-{k}" for k in "ABC"],
        wrap="evaluate",
        note="Our own program has a span and starts Gemini CLI three times below it, with TRACEPARENT.",
    )


@scenario("gemini")
def gemini_mcp():
    s = gemini_steps()
    shop = {
        "mcpServers": {
            "shop": {
                "command": "python3",
                "args": [f"{HOME}/mcp_shop.py"],
                "env": {"TOOL_LOG": f"{HOME}/logs/gemini-cli-mcp.tools"},
                "trust": True,
            }
        }
    }
    gemini(
        "mcp",
        [
            agent(
                "main",
                "TASK-MAIN",
                s[0],
                say("What does it cost?", call("mcp_shop_price", item="lamp")),
                say("And this?", call("mcp_shop_price", item="table")),
                say("How many?", call("mcp_shop_stock", item="chair", shop="main")),
                say("Done."),
            )
        ],
        main_run(),
        settings=shop,
        note="The second price fails, because the shop does not know the item.",
    )


@scenario("gemini")
def gemini_subagent():
    s = gemini_steps()
    helper = {
        "key": "helper",
        "match": "TASK-HELPER",
        "steps": [
            say("I look.", call("read_file", file_path=f"{HOME}/repo/docs/rules.md")),
            say("And here.", call("grep_search", pattern="percent")),
            say("I have it.", call("complete_task", result={"response": "It must divide by 100."})),
        ],
    }
    gemini(
        "subagent",
        [
            agent(
                "main",
                "TASK-MAIN",
                s[0],
                say(
                    "I ask a helper.",
                    call(
                        "invoke_agent",
                        agent_name="generalist",
                        prompt="What do the rules say? TASK-HELPER",
                    ),
                ),
                s[3],
                s[4],
                say("Done."),
            ),
            helper,
        ],
        main_run(helpers=["helper"]),
    )


@scenario("gemini")
def gemini_model_error():
    gemini(
        "model_error",
        [
            agent(
                "main",
                "TASK-MAIN",
                *gemini_steps()[:2],
                {"error": 400, "message": "The request is not valid"},
            )
        ],
        main_run("model error"),
        complete=False,
        note="It answers 400, because Gemini CLI repeats 429 and 500 for minutes.",
    )


@scenario("gemini")
def gemini_killed():
    gemini(
        "killed",
        [agent("main", "TASK-MAIN", *gemini_steps()[:3], {"hang": True})],
        main_run("killed"),
        kill=True,
        complete=False,
        env={"OTEL_BSP_SCHEDULE_DELAY": "200"},
    )


# --- OpenCode ---------------------------------------------------------------------------------------------------


def opencode_steps(repo=f"{HOME}/repo"):
    path = f"{repo}/calc.py"
    return [
        say(WHY[0], call("read", filePath=path)),
        say(WHY[1], call("grep", pattern="discount")),
        say(WHY[2], call("bash", command="./run_tests.sh", description="Run the tests")),
        say(
            WHY[3],
            call("edit", filePath=path, oldString="percent / 10\n", newString="percent / 100\n"),
        ),
        say(WHY[4], call("bash", command="./run_tests.sh", description="Run the tests")),
        say(WHY[5], call("bash", command="git diff --stat", description="Show the change")),
        say("Done."),
    ]


@scenario("opencode")
def opencode_single():
    scene = Scene(
        "opencode",
        "single",
        "1.19.6",
        [agent("main", "TASK-MAIN", *opencode_steps())],
        side="A title",
    )
    home = f"{HOME}/homes/{scene.name}"
    shutil.rmtree(home, ignore_errors=True)
    os.makedirs(home)
    config = {
        "share": "disabled",
        "autoupdate": False,
        "permission": "allow",
        "provider": {
            "fake": {
                "npm": "@ai-sdk/openai-compatible",
                "name": "fake",
                "options": {"baseURL": f"{scene.url}/v1", "apiKey": "dummy"},
                "models": {
                    "scripted-model": {
                        "name": "scripted",
                        "limit": {"context": 200000, "output": 8000},
                    }
                },
            }
        },
    }
    with open(f"{home}/opencode.json", "w") as out:
        json.dump(config, out)
    env = {
        "HOME": home,
        "OPENCODE_CONFIG": f"{home}/opencode.json",
        "OPENCODE_DISABLE_AUTOUPDATE": "1",
        "OPENCODE_DISABLE_MODELS_FETCH": "1",
    }
    scene.run(
        [
            f"{NODE}/opencode",
            "run",
            "--format",
            "json",
            "-m",
            "fake/scripted-model",
            f"{TASK} TASK-MAIN",
        ],
        env,
        keep="events.jsonl",
    )
    with open(f"{scene.evidence}/events.jsonl") as file:
        session = json.loads(next(line for line in file if "sessionID" in line))["sessionID"]
    made = subprocess.run(
        [f"{NODE}/opencode", "export", session],
        cwd=scene.repo,
        env={**os.environ, **env},
        capture_output=True,
        text=True,
    )
    with open(f"{scene.folder}/session.json", "w") as out:
        out.write(made.stdout)
    shutil.copy(f"{scene.evidence}/events.jsonl", f"{scene.folder}/events.jsonl")
    scene.truth(
        main_run(),
        note="events.jsonl is the output of `opencode run --format json`, and session.json that of `opencode export`.",
    )


if __name__ == "__main__":
    program, names = sys.argv[1], sys.argv[2:]
    for name in names or SCENARIOS[program]:
        try:
            SCENARIOS[program][name]()
        except Exception as problem:
            print(f"!! {program} {name}: {type(problem).__name__}: {problem}", flush=True)
        sys.stdout.flush()
