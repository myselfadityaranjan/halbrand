"""Harbor: jobs with a small task of our own in Docker.

    python3 run_harbor.py [scenario ...]      without names: all of them

Terminus 2 runs beside the containers and asks the scripted service of this machine. The other agents run inside of the container,
so their task brings the same service along as a second container, `fake`.
"""

import json
import os
import shutil
import sys

from lab import HOME, Scene, agent, call, repository, say
from run_cli import (
    CODEX_STEPS,
    DONE,
    FIX,
    LIMIT,
    SHELL,
    TASK,
    VENVS,
    WHY,
    bash,
    gemini_steps,
    opencode_steps,
)
from run_lib import FINISH, openhands_steps

VERSION = "0.32.0"
SCENARIOS = {}
MAKERS = [
    "api.openai.com",
    "chatgpt.com",
    "ab.chatgpt.com",
    "api.anthropic.com",
    "generativelanguage.googleapis.com",
    "cloudcode-pa.googleapis.com",
    "play.googleapis.com",
    "api.lmnr.ai",
    "opencode.ai",
]  # not models.dev: OpenCode needs its list of models
COMPOSE = f"""services:
  main:
    depends_on: [fake]
    extra_hosts: {json.dumps([f"{host}:127.0.0.1" for host in MAKERS])}
  fake:
    image: python:3.12-slim
    command: ["python3", "/lab/fake_model.py", "8900"]
    environment: {{ FAKE_HOST: "0.0.0.0", REAL_HOME: /lab/home }}
    volumes:
      - {HOME}/fake_model.py:/lab/fake_model.py:ro
      - {HOME}/plays:/lab/home/plays:ro
      - {HOME}/logs:/lab/home/logs
"""


def task(name, word, inside, seconds=300):
    """A task folder: the calc repository in a small image, and a test that writes the reward."""
    folder = f"{HOME}/data/harbor/{name}"
    shutil.rmtree(folder, ignore_errors=True)
    for part in ("environment", "tests", "solution"):
        os.makedirs(f"{folder}/{part}")
    repository(f"{folder}/environment/repo")
    shutil.rmtree(f"{folder}/environment/repo/.git", ignore_errors=True)
    files = {
        "instruction.md": f"{TASK} The repository is in /app. {word}\n",
        "task.toml": 'schema_version = "1.4"\n\n[task]\nname = "shop/%s"\n\n[agent]\ntimeout_sec = %d.0\n\n[verifier]\ntimeout_sec = 60.0\n'
        % (name, seconds),
        "environment/Dockerfile": "FROM python:3.12-slim\nRUN apt-get update && apt-get install -y --no-install-recommends tmux asciinema git curl ca-certificates procps && rm -rf /var/lib/apt/lists/*\n"
        "COPY repo /app\nWORKDIR /app\nRUN git init -q && git add -A && git -c user.name=Example -c user.email=example@example.invalid commit -qm start\n",
        "tests/test.sh": "#!/bin/bash\ncd /app && if python3 test_calc.py; then reward=1; else reward=0; fi\necho $reward > /logs/verifier/reward.txt\n",
        "solution/solve.sh": f"#!/bin/bash\ncd /app && {FIX}\n",
    }
    if inside:
        files["environment/docker-compose.yaml"] = COMPOSE
    for path, text in files.items():
        with open(f"{folder}/{path}", "w") as out:
            out.write(text)
    os.chmod(f"{folder}/tests/test.sh", 0o755)
    os.chmod(f"{folder}/solution/solve.sh", 0o755)
    return folder


def harbor(
    name,
    agents,
    runs,
    options,
    tasks=(("calc", "TASK-MAIN"),),
    complete=True,
    note="",
    sequential=True,
    inside=False,
    side=None,
    seconds=300,
):
    scene = Scene("harbor", name, VERSION, agents, side=side)
    data = f"{HOME}/data/harbor-{name}"
    shutil.rmtree(data, ignore_errors=True)
    os.makedirs(data)
    for one, word in tasks:
        shutil.move(task(one, word, inside, seconds), f"{data}/{one}")
    url = f"http://fake:8900/s/{scene.name}/v1" if inside else f"{scene.url}/v1"
    command = [
        f"{VENVS}/harbor/bin/harbor",
        "run",
        "-p",
        data if len(tasks) > 1 else f"{data}/{tasks[0][0]}",
        "-o",
        f"{scene.folder}/jobs",
        "-n",
        "1",
        "-y",
        "--job-name",
        name,
        *[o.replace("{url}", url) for o in options],
    ]
    scene.run(
        command,
        {
            "HARBOR_TELEMETRY": "off",
            "OPENAI_API_KEY": "dummy",
            "GEMINI_API_KEY": "dummy",
            "LITELLM_LOCAL_MODEL_COST_MAP": "True",
            "HOME": f"{HOME}/homes/{scene.name}",
        },
        timeout=600,
    )
    scene.truth(runs, complete=complete, note=note, sequential=sequential, unanswered_ok=("bash",))


def scenario(function):
    SCENARIOS[function.__name__] = function
    return function


def typed(*commands, done=False, why=""):
    """An answer of Terminus 2: JSON in the text, with keys to type."""
    keys = [{"keystrokes": c + "\n", "duration": 1.0} for c in commands]
    calls = [call("bash_command", keystrokes=k["keystrokes"], duration=k["duration"]) for k in keys]
    calls += [call("mark_task_complete")] if done else []
    return say(
        json.dumps({"analysis": why, "plan": "Go on.", "commands": keys, "task_complete": done}),
        meant=calls or None,
    )


TERMINUS = [
    "-a",
    "terminus-2",
    "-m",
    "openai/scripted-model",
    "--ak",
    "api_base={url}",
    "--ak",
    'model_info={"max_input_tokens": 200000, "max_output_tokens": 8000, "input_cost_per_token": 0, "output_cost_per_token": 0}',
]
KEYS = [
    typed("cat calc.py", why=WHY[0]),
    typed("grep -n discount *.py", "./run_tests.sh", why="Two commands in one answer."),
    typed(FIX, why=WHY[3]),
    typed("./run_tests.sh", why=WHY[4]),
    typed(done=True, why="It works."),
    typed(done=True, why="I am sure."),
]


@scenario
def terminus():
    harbor(
        "terminus",
        [agent("main", "TASK-MAIN", *KEYS, by="count")],
        [{"agent": "main", "ended": "done", "task": "calc"}],
        TERMINUS,
        note="Terminus 2 writes its commands as JSON into the text. trajectory.json has them as `bash_command`, and `mark_task_complete` for an answer that says `task_complete`.",
    )


@scenario
def terminus_tasks():
    agents = [
        agent("a", "TASK-A", *KEYS, by="count"),
        agent("b", "TASK-B", *KEYS[:2], KEYS[4], KEYS[5], by="count"),
        agent("c", "TASK-C", KEYS[0], LIMIT, by="count"),
    ]
    harbor(
        "terminus_tasks",
        agents,
        [
            {"agent": "a", "task": "calc-a", "ended": "done"},
            {"agent": "b", "task": "calc-b", "ended": "done"},
            {"agent": "c", "task": "calc-c", "ended": "model error"},
        ],
        TERMINUS,
        tasks=(("calc-a", "TASK-A"), ("calc-b", "TASK-B"), ("calc-c", "TASK-C")),
        complete=False,
        note="A job with three trials. The second one leaves the repository broken, so its reward is 0.",
    )


@scenario
def mini_swe_agent():
    steps = [say(w, bash(c)) for w, c in zip(WHY, SHELL)] + [say("It works.", bash(DONE))]
    harbor(
        "mini_swe_agent",
        [agent("main", "TASK-MAIN", *steps)],
        [{"agent": "main", "ended": "done", "task": "calc"}],
        [
            "-a",
            "mini-swe-agent",
            "-m",
            "openai/gpt-4.1",
            "--ak",
            "version=3.1.0",
            "--base-url",
            "{url}",
        ],
        inside=True,
        note="mini-swe-agent 3.1.0 inside the container.",
    )


@scenario
def codex():
    harbor(
        "codex",
        [agent("main", "TASK-MAIN", *CODEX_STEPS)],
        [{"agent": "main", "ended": "done", "task": "calc"}],
        ["-a", "codex", "-m", "openai/gpt-5.5", "--ak", "version=0.180.0", "--base-url", "{url}"],
        inside=True,
        note="Codex 0.180.0 inside the container.",
    )


@scenario
def openhands_sdk():
    # Harbor gives this agent no tool `grep`. The SDK would run such a call as a command of `terminal`.
    steps = openhands_steps("/app")
    steps[1] = say(WHY[1], call("terminal", command="grep -rn discount ."))
    harbor(
        "openhands_sdk",
        [agent("main", "TASK-MAIN", *steps[:5], FINISH)],
        [{"agent": "main", "ended": "done", "task": "calc"}],
        [
            "-a",
            "openhands-sdk",
            "-m",
            "openai/scripted-model",
            "--ak",
            "version=1.73.1",
            "--base-url",
            "{url}",
        ],
        inside=True,
        note="The OpenHands SDK 1.73.1 inside the container.",
    )


@scenario
def gemini_cli():
    harbor(
        "gemini_cli",
        [agent("main", "TASK-MAIN", *gemini_steps("/app"))],
        [{"agent": "main", "ended": "done", "task": "calc"}],
        [
            "-a",
            "gemini-cli",
            "-m",
            "google/gemini-2.5-pro",
            "--ak",
            "version=0.74.1",
            "--base-url",
            "{url}",
        ],
        inside=True,
        side="A title",
        note="Gemini CLI 0.74.1 inside the container.",
    )


@scenario
def opencode():
    harbor(
        "opencode",
        [agent("main", "TASK-MAIN", *opencode_steps("/app"))],
        [{"agent": "main", "ended": "done", "task": "calc"}],
        ["-a", "opencode", "-m", "openai/gpt-5.2", "--ak", "version=1.19.6", "--base-url", "{url}"],
        inside=True,
        side="A title",
        note="OpenCode 1.19.6 inside the container.",
    )


@scenario
def timeout():
    harbor(
        "timeout",
        [agent("main", "TASK-MAIN", *KEYS[:2], {"hang": True}, by="count")],
        [{"agent": "main", "ended": "timeout", "task": "calc"}],
        TERMINUS,
        seconds=25,
        complete=False,
        note="The model does not answer the third question, so Harbor stops the agent after 25 seconds.",
    )


@scenario
def attempts():
    harbor(
        "attempts",
        [
            agent(
                "main",
                "TASK-MAIN",
                *[say(w, bash(c)) for w, c in zip(WHY, SHELL)],
                say("It works.", bash(DONE)),
            )
        ],
        [{"agent": "main", "ended": "done", "task": "calc", "epoch": n} for n in (1, 2)],
        [
            "-a",
            "mini-swe-agent",
            "-m",
            "openai/gpt-4.1",
            "--ak",
            "version=3.1.0",
            "--base-url",
            "{url}",
            "-k",
            "2",
        ],
        inside=True,
        note="Two attempts at the same task (-k 2), so two trials with the same calls.",
    )


@scenario
def oracle():
    harbor(
        "oracle",
        [],
        [{"calls": [], "ended": "no call", "task": "calc"}],
        ["-a", "oracle"],
        note="The agent `oracle` runs the solution of the task, without a model and without a trajectory.",
    )


if __name__ == "__main__":
    for name in sys.argv[1:] or SCENARIOS:
        try:
            SCENARIOS[name]()
        except Exception as problem:
            print(f"!! harbor {name}: {type(problem).__name__}: {problem}", flush=True)
        sys.stdout.flush()
