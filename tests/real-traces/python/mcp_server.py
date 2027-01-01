"""A small MCP server with two tools, which runs in a process of its own.

It sends spans itself if MCP_SPANS=1: those that its library makes, or those of the
instrumentation that is named in MCP_INSTRUMENTATION.
"""

import os
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from tools import write_down

if os.environ.get("MCP_SPANS") == "1":
    from opentelemetry import trace
    from opentelemetry.exporter.otlp.proto.http.trace_exporter import OTLPSpanExporter
    from opentelemetry.sdk.resources import Resource
    from opentelemetry.sdk.trace import TracerProvider
    from opentelemetry.sdk.trace.export import SimpleSpanProcessor

    provider = TracerProvider(resource=Resource({"service.name": "shop-server"}))
    provider.add_span_processor(SimpleSpanProcessor(OTLPSpanExporter()))
    trace.set_tracer_provider(provider)
    which = os.environ.get("MCP_INSTRUMENTATION")
    if which == "openinference":
        from openinference.instrumentation.mcp import MCPInstrumentor

        MCPInstrumentor().instrument(tracer_provider=provider)
    elif which == "openllmetry":
        from opentelemetry.instrumentation.mcp import McpInstrumentor

        McpInstrumentor().instrument(tracer_provider=provider)

try:
    from fastmcp import FastMCP
except ImportError:
    try:
        from mcp.server.fastmcp import FastMCP
    except ImportError:
        from mcp.server import MCPServer as FastMCP

server = FastMCP("shop")


@server.tool()
def lookup_price(item: str, currency: str) -> str:
    """Look up the price of an item in the shop."""
    arguments = {"item": item, "currency": currency}
    write_down("start", "lookup_price", arguments)
    time.sleep(0.05)
    write_down("end", "lookup_price", arguments)
    return "2.00"


@server.tool()
def add_note(title: str, text: str) -> str:
    """Write a note into the book of the shop."""
    arguments = {"title": title, "text": text}
    write_down("start", "add_note", arguments)
    time.sleep(0.03)
    write_down("end", "add_note", arguments)
    return "written"


if __name__ == "__main__":
    server.run()
