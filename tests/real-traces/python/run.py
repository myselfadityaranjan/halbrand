"""Runs programs in their scenarios and keeps what the collector wrote.

    python3 run.py PROGRAM [SCENARIO ...]

Each scenario gets a scripted model and a collector of its own, so that a file holds
nothing else. Writes OUT/PROGRAM/SCENARIO/spans.jsonl and truth.json. The logs of the
model, the tools, the collector and the program go to LOGS/PROGRAM/SCENARIO.
"""

import os
import shutil
import signal
import socket
import subprocess
import sys
import time

import truth
from programs_table import PROGRAMS

HERE = os.path.dirname(os.path.abspath(__file__))
WORK = os.environ.get("WORK", "/work")
OUT = os.environ.get("OUT", f"{WORK}/out")
LOGS = os.environ.get("LOGS", f"{WORK}/logs")
COLLECTOR = os.environ.get("COLLECTOR", f"{WORK}/otelcol/otelcol-contrib")
TIME_LIMIT = 100


def free_port():
    with socket.socket() as probe:
        probe.bind(("127.0.0.1", 0))
        return probe.getsockname()[1]


def wait_for(port, process, seconds=20):
    end = time.time() + seconds
    while time.time() < end:
        if process.poll() is not None:
            raise RuntimeError(f"stopped at once: {process.args}")
        try:
            socket.create_connection(("127.0.0.1", port), 0.2).close()
            return
        except OSError:
            time.sleep(0.05)
    raise RuntimeError(f"does not listen: {process.args}")


def ended_calls(tool_log):
    if not os.path.exists(tool_log):
        return 0
    with open(tool_log, encoding="utf-8") as lines:
        return sum('"event": "end"' in line for line in lines)


def kill_after_third_call(process, tool_log):
    """SIGKILL as soon as the third call is over and its span had time to leave."""
    end = time.time() + TIME_LIMIT
    while time.time() < end and process.poll() is None:
        if ended_calls(tool_log) >= 3:
            time.sleep(1.5)
            os.killpg(process.pid, signal.SIGKILL)
            return
        time.sleep(0.02)


def run(name, scenario):
    program = PROGRAMS[name]
    out, logs = f"{OUT}/{name}/{scenario}", f"{LOGS}/{name}/{scenario}"
    for folder in (out, logs):
        shutil.rmtree(folder, ignore_errors=True)
        os.makedirs(folder)
    model_port, port, grpc_port = free_port(), free_port(), free_port()
    tool_log, model_log = f"{logs}/tools.jsonl", f"{logs}/model.jsonl"
    python = f"{WORK}/venvs/{program['venv']}/bin/python"
    time_limit = program.get("time_limit", TIME_LIMIT)
    env = {
        "PATH": f"{WORK}/venvs/{program['venv']}/bin:/usr/local/bin:/usr/bin:/bin",
        "HOME": f"{WORK}/home",
        "LANG": "C.UTF-8",
        "PYTHONUNBUFFERED": "1",
        "TOOL_LOG": tool_log,
        "MODEL_URL": f"http://127.0.0.1:{model_port}/v1",
        "OPENAI_BASE_URL": f"http://127.0.0.1:{model_port}/v1",
        "OPENAI_API_BASE": f"http://127.0.0.1:{model_port}/v1",
        "OPENAI_API_KEY": "dummy",
        "OTEL_EXPORTER_OTLP_ENDPOINT": f"http://127.0.0.1:{port}",
        "OTEL_EXPORTER_OTLP_PROTOCOL": "http/protobuf",
        "COLLECTOR_GRPC": f"http://127.0.0.1:{grpc_port}",
        **program.get("env", {}),
    }
    if not scenario.endswith("_default"):
        env.update(program.get("record", {}))
    env.update(program.get("scenario_env", {}).get(scenario, {}))
    if scenario == "killed":
        env["OTEL_BSP_SCHEDULE_DELAY"] = "200"
    os.makedirs(env["HOME"], exist_ok=True)
    collector_env = {
        **os.environ,
        "COLLECTOR_PORT": str(port),
        "COLLECTOR_GRPC_PORT": str(grpc_port),
        "COLLECTOR_FILE": f"{out}/spans.jsonl",
    }
    helpers = []
    code = None
    try:
        with open(f"{logs}/collector.log", "w") as log:
            helpers.append(
                subprocess.Popen(
                    [COLLECTOR, "--config", f"{HERE}/collector.yaml"],
                    env=collector_env,
                    stdout=log,
                    stderr=log,
                )
            )
        with open(f"{logs}/model_process.log", "w") as log:
            helpers.append(
                subprocess.Popen(
                    [
                        sys.executable,
                        f"{HERE}/fake_model.py",
                        str(model_port),
                        model_log,
                        *program.get("model_options", []),
                    ],
                    stdout=log,
                    stderr=log,
                )
            )
        wait_for(port, helpers[0])
        wait_for(model_port, helpers[1])
        with open(f"{logs}/program.log", "w") as log:
            process = subprocess.Popen(
                [python, f"{HERE}/programs/{program['file']}", scenario],
                env=env,
                cwd=env["HOME"],
                stdin=subprocess.DEVNULL,
                stdout=log,
                stderr=log,
                start_new_session=True,
            )
            if scenario == "killed":
                kill_after_third_call(process, tool_log)
            try:
                code = process.wait(time_limit)
            except subprocess.TimeoutExpired:
                code = "time limit"
            try:
                os.killpg(process.pid, signal.SIGKILL)  # children that stayed behind
            except ProcessLookupError:
                pass
        time.sleep(0.5)
    finally:
        for helper in helpers:
            helper.terminate()
        for helper in helpers:
            try:
                helper.wait(15)
            except subprocess.TimeoutExpired:
                helper.kill()
    problems = truth.write(name, program, scenario, out, logs, code, python)
    spans = truth.count_spans(f"{out}/spans.jsonl")
    print(
        f"{name:32} {scenario:20} exit {code!s:10} {spans:4} spans  {'; '.join(problems) or 'ok'}",
        flush=True,
    )
    return not problems


if __name__ == "__main__":
    name = sys.argv[1]
    for scenario in sys.argv[2:] or PROGRAMS[name]["scenarios"]:
        try:
            run(name, scenario)
        except Exception as error:  # the others can still run
            print(f"{name:32} {scenario:20} FAILED {type(error).__name__}: {error}", flush=True)
