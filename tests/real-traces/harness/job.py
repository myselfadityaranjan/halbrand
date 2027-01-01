"""An evaluation script with a span of its own that starts a program several times below it.

python job.py <name of the span> <list of commands as JSON>"""

import json
import os
import subprocess
import sys

from opentelemetry import trace
from opentelemetry.exporter.otlp.proto.http.trace_exporter import OTLPSpanExporter
from opentelemetry.propagate import inject
from opentelemetry.sdk.resources import Resource
from opentelemetry.sdk.trace import TracerProvider
from opentelemetry.sdk.trace.export import BatchSpanProcessor

provider = TracerProvider(resource=Resource.create({"service.name": "evaluation"}))
provider.add_span_processor(
    BatchSpanProcessor(OTLPSpanExporter(endpoint="http://127.0.0.1:4318/v1/traces"))
)
trace.set_tracer_provider(provider)
with trace.get_tracer("evaluation").start_as_current_span(sys.argv[1]):
    for command in json.loads(sys.argv[2]):
        carrier = {}
        inject(carrier)
        subprocess.run(
            command,
            env={**os.environ, "TRACEPARENT": carrier["traceparent"]},
            stdin=subprocess.DEVNULL,
        )
provider.shutdown()
