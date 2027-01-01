"""What every scenario needs: a fresh little repository, a play, a collector, and the truth at the end."""

import glob
import json
import os
import shutil
import signal
import socket
import subprocess
import time

HOME = os.path.dirname(os.path.abspath(__file__))
OUT = os.environ.get("REAL_OUT", f"{HOME}/out")
EVIDENCE = os.environ.get("REAL_EVIDENCE", f"{HOME}/evidence")
MODEL = os.environ.get("FAKE_URL", "http://127.0.0.1:8900")
COLLECTOR = os.environ.get("COLLECTOR", f"{HOME}/bin/otelcol-contrib")

CALC = '''"""Sums for the shop."""


def total(prices):
    return sum(prices)


def discount(price, percent):
    return price - price * percent / 10
'''
TEST = """from calc import discount, total

assert total([1, 2, 3]) == 6, "total"
assert discount(200, 10) == 180, "discount"
print("2 tests passed")
"""
RUN = """#!/bin/sh
# Notes in the log of the tools that it really ran.
printf '{"time": %s, "by": "run_tests.sh", "tool": "run_tests.sh", "arguments": "%s"}\\n' "$(date +%s.%N)" "$*" >> "${TOOL_LOG:-/dev/null}"
exec python3 test_calc.py
"""


def repository(path):
    """Makes the repository: `discount` is wrong, so the tests fail until 10 becomes 100."""
    shutil.rmtree(path, ignore_errors=True)
    os.makedirs(f"{path}/docs")
    files = {
        "calc.py": CALC,
        "test_calc.py": TEST,
        "run_tests.sh": RUN,
        "README.md": "# calc\n\nSums for the shop.\n",
        "docs/rules.md": "A discount is given in percent.\n",
    }
    for name, text in files.items():
        with open(f"{path}/{name}", "w") as file:
            file.write(text)
    os.chmod(f"{path}/run_tests.sh", 0o755)
    me = ["-c", "user.name=Example", "-c", "user.email=example@example.invalid"]
    for command in (
        ["init", "-q", "-b", "main"],
        ["add", "."],
        [*me, "commit", "-q", "-m", "Start"],
    ):
        subprocess.run(["git", "-C", path, *command], check=True)
    return path


def call(tool, _input=None, _namespace=None, **arguments):
    made = (
        {"tool": tool, "input": _input}
        if _input is not None
        else {"tool": tool, "arguments": arguments}
    )
    if _namespace:
        made["namespace"] = _namespace
    return made


def refused(made):
    """A call that the program does not run, because there is no such tool or a value is missing."""
    return {**made, "ran": False}


def say(text=None, *calls, **more):
    return {**({"text": text} if text else {}), **({"calls": list(calls)} if calls else {}), **more}


def agent(key, match, *steps, **more):
    return {"key": key, "match": match, "steps": list(steps), **more}


class Collector:
    """The real collector with the configuration of Halbrand's page. Each scenario has one of its own."""

    def __init__(self, folder, signals=("traces",), port=4318, file="traces.jsonl"):
        self.port, self.folder = port, folder
        os.makedirs(folder, exist_ok=True)
        pipelines = "".join(
            f"    {s}:\n      receivers: [otlp]\n      exporters: [file]\n" for s in signals
        )
        self.config = f"{HOME}/logs/collector-{port}.yaml"
        with open(self.config, "w") as out:
            out.write(f"""receivers:
  otlp:
    protocols:
      http:
        endpoint: 127.0.0.1:{port}
exporters:
  file:
    path: {folder}/{file}
    create_directory: true
service:
  telemetry:
    metrics:
      level: none
  pipelines:
{pipelines}""")

    def __enter__(self):
        self.log = open(f"{HOME}/logs/collector-{self.port}.log", "a")
        self.process = subprocess.Popen(
            [COLLECTOR, "--config", self.config], stdout=self.log, stderr=self.log
        )
        for _ in range(150):
            with socket.socket() as probe:
                if probe.connect_ex(("127.0.0.1", self.port)) == 0:
                    return self
            time.sleep(0.1)
        raise RuntimeError("the collector did not start")

    def __exit__(self, *_):
        time.sleep(1)
        self.process.send_signal(signal.SIGTERM)
        self.process.wait(20)


class Scene:
    """One scenario of one program."""

    def __init__(self, program, scenario, version, agents, side=None, instrumentation=None):
        self.program, self.scenario, self.version, self.instrumentation = (
            program,
            scenario,
            version,
            instrumentation,
        )
        self.name = f"{program}-{scenario}"
        self.folder = f"{OUT}/{program}/{scenario}"
        self.evidence = f"{EVIDENCE}/{program}/{scenario}"
        for folder in (self.folder, self.evidence):
            shutil.rmtree(folder, ignore_errors=True)
            os.makedirs(folder)
        for old in glob.glob(f"{HOME}/logs/{self.name}.*"):
            os.remove(old)
        self.agents = agents
        self.play = f"{HOME}/plays/{self.name}.json"
        with open(self.play, "w") as out:
            json.dump(
                {"agents": agents, **({"side": side} if side is not None else {})}, out, indent=1
            )
        self.tool_log = f"{HOME}/logs/{self.name}.tools"
        self.repo = repository(f"{HOME}/repo")
        self.url = f"{MODEL}/s/{self.name}"
        # The service counts what it served by the name of the play, so a second try needs a new start.
        subprocess.run(
            ["curl", "-s", "-X", "POST", f"{MODEL}/reset/{self.name}"], capture_output=True
        )

    def run(
        self,
        command,
        env=None,
        cwd=None,
        timeout=180,
        kill=False,
        keep="output.txt",
        stop=signal.SIGKILL,
    ):
        """Runs the program. With `kill`, it is stopped as soon as the model is asked for the fourth time."""
        base = {
            k: v
            for k, v in os.environ.items()
            if k in ("PATH", "HOME", "LANG", "USER", "SHELL", "TERM")
        }
        base.update({"TOOL_LOG": self.tool_log, "NO_COLOR": "1", **(env or {})})
        with open(f"{self.evidence}/{keep}", "ab") as out:
            process = subprocess.Popen(
                command,
                cwd=cwd or self.repo,
                env=base,
                stdout=out,
                stderr=out,
                stdin=subprocess.DEVNULL,
                start_new_session=True,
            )
            end, flag = time.time() + timeout, f"{HOME}/logs/{self.name}.kill"
            while process.poll() is None:
                if kill and os.path.exists(flag):
                    time.sleep(2.5)  # so that spans that have ended are sent
                    if command[0] == "sudo":  # a program of root takes no signal from us
                        subprocess.run(
                            ["sudo", "-n", "kill", f"-{int(stop)}", "--", f"-{process.pid}"]
                        )
                    else:
                        os.killpg(process.pid, stop)
                    process.wait(30)
                    return "killed"
                if time.time() > end:
                    os.killpg(process.pid, signal.SIGKILL)
                    process.wait()
                    print(f"!! {self.name}: too slow")
                    return "too slow"
                time.sleep(0.05)
        return process.returncode

    def served(self):
        path = f"{HOME}/logs/{self.name}.jsonl"
        return [json.loads(line) for line in open(path)] if os.path.exists(path) else []

    def calls_of(self, key):
        """The calls of an agent as the model asked for them, once each, with whether an answer came back."""
        entries = self.served()
        came_back = {}
        for entry in entries:
            came_back.update(entry.get("outputs") or {})
        steps, calls = {}, []
        for entry in entries:
            if entry.get("agent") == key and entry.get("meant"):
                steps[entry["step"]] = [{**c, "id": None} for c in entry["meant"]]
            elif entry.get("agent") == key and entry.get("calls"):
                # A repeated request is answered again with new ids; the answer that was used counts.
                used = any(c["id"] in came_back for c in entry["calls"])
                if entry["step"] not in steps or used:
                    steps[entry["step"]] = entry["calls"]
        for step in sorted(steps):
            for c in steps[step]:
                made = {"tool": c["tool"], "arguments": c.get("arguments", c.get("input"))}
                made.update({name: c[name] for name in ("namespace", "inside", "ran") if name in c})
                calls.append((step, made, c["id"] is None or c["id"] in came_back))
        return calls

    def truth(self, runs, complete=True, note="", sequential=False, unanswered_ok=()):
        """Writes truth.json. `runs` is a list of {"agent": key, "ended": ..., "helpers": [keys]}."""
        made = []
        for run in runs:
            # Only a program without the fake service gives its calls itself.
            calls = (
                [(i, c, True) for i, c in enumerate(run["calls"])]
                if "calls" in run
                else self.calls_of(run["agent"])
            )
            sizes = [
                sum(1 for s, _, _ in calls if s == step)
                for step in sorted({s for s, _, _ in calls})
            ]
            for step, c, answered in calls:
                if not answered and c["tool"] not in unanswered_ok:
                    print(f"-- {self.name}: no answer came back for {c['tool']} in step {step}")
            helpers = [
                {"agent": key, "calls": [c for _, c, _ in self.calls_of(key)]}
                for key in run.get("helpers", [])
            ]
            made.append(
                {
                    **{k: v for k, v in run.items() if k in ("task", "epoch")},
                    "calls": [c for _, c, _ in calls],
                    "order_is_fixed": sequential or all(size == 1 for size in sizes),
                    "asked_together": sizes,
                    "ended": run["ended"],
                    "subagent_calls": sum(len(h["calls"]) for h in helpers),
                    **({"subagents": helpers} if helpers else {}),
                }
            )
        truth = {
            "program": self.program,
            "version": self.version,
            "instrumentation": self.instrumentation,
            "scenario": self.scenario,
            "complete": complete,
            "runs": made,
            "note": note,
        }
        with open(f"{self.folder}/truth.json", "w") as out:
            json.dump(truth, out, indent=1)
        for ending in ("jsonl", "tools"):
            if os.path.exists(f"{HOME}/logs/{self.name}.{ending}"):
                shutil.copy(
                    f"{HOME}/logs/{self.name}.{ending}",
                    f"{self.evidence}/{'model' if ending == 'jsonl' else 'tools'}.jsonl",
                )
        shutil.copy(self.play, f"{self.evidence}/play.json")
        files = sum(len(names) for _, _, names in os.walk(self.folder)) - 1
        print(
            f"== {self.name}: {files} files, calls {[len(r['calls']) for r in made]}, helpers {[r['subagent_calls'] for r in made]}"
        )
        return truth

    def also(self, program, instrumentation=None):
        """The same truth for a second kind of file of the same run."""
        folder = f"{OUT}/{program}/{self.scenario}"
        os.makedirs(folder, exist_ok=True)
        with open(f"{self.folder}/truth.json") as file:
            truth = json.load(file)
        truth.update(program=program, instrumentation=instrumentation)
        with open(f"{folder}/truth.json", "w") as out:
            json.dump(truth, out, indent=1)
