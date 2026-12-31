"""What the programs share: the scenario, the address of the scripted model, the exporter."""

import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)

from plays import role, task  # noqa: E402,F401

SCENARIO = sys.argv[1] if len(sys.argv) > 1 else "single"
MODEL = "scripted-1"
BASE_URL = os.environ.get("MODEL_URL", "http://127.0.0.1:9000/v1")
KEY = "dummy"
DEFAULTS = SCENARIO.endswith("_default")  # no setting that asks for arguments
INSTRUMENTATION = os.environ.get("INSTRUMENTATION", "")

MCP_COMMAND = sys.executable
MCP_ARGUMENTS = [os.path.join(HERE, "mcp_server.py")]
MCP_ENV = {
    name: value
    for name, value in os.environ.items()
    if name
    in (
        "PATH",
        "HOME",
        "TOOL_LOG",
        "MCP_SPANS",
        "MCP_INSTRUMENTATION",
        "OTEL_EXPORTER_OTLP_ENDPOINT",
        "PYTHONWARNINGS",
    )
}


def tracer_provider(service, make_global=True):
    """A provider as the documentation of most programs shows it: batches over OTLP/HTTP.

    The runner makes the batches short with OTEL_BSP_SCHEDULE_DELAY where a process is killed.
    """
    from opentelemetry import trace
    from opentelemetry.exporter.otlp.proto.http.trace_exporter import OTLPSpanExporter
    from opentelemetry.sdk.resources import Resource
    from opentelemetry.sdk.trace import TracerProvider
    from opentelemetry.sdk.trace.export import BatchSpanProcessor

    provider = TracerProvider(resource=Resource.create({"service.name": service}))
    provider.add_span_processor(BatchSpanProcessor(OTLPSpanExporter()))
    if make_global:
        trace.set_tracer_provider(provider)
    return provider


def flush():
    from opentelemetry import trace

    provider = trace.get_tracer_provider()
    if hasattr(provider, "force_flush"):
        provider.force_flush()


def evaluation_span():
    """The parent span of the scenario 'job', as a script for evaluations would write it."""
    from opentelemetry import trace

    return trace.get_tracer("my_evaluation").start_as_current_span(
        "evaluation", attributes={"evaluation.name": "nightly", "evaluation.tasks": 3}
    )
