"""The same shop with the official MCP package, which writes spans itself if OpenTelemetry is set up."""

import json
import os
import time

from opentelemetry import trace
from opentelemetry.exporter.otlp.proto.http.trace_exporter import OTLPSpanExporter
from opentelemetry.sdk.resources import Resource
from opentelemetry.sdk.trace import TracerProvider
from opentelemetry.sdk.trace.export import SimpleSpanProcessor

provider = TracerProvider(resource=Resource.create({"service.name": "shop-server"}))
provider.add_span_processor(SimpleSpanProcessor(OTLPSpanExporter(endpoint=os.environ["SHOP_OTLP"])))
trace.set_tracer_provider(provider)

try:
    from mcp.server.mcpserver import MCPServer as Server
except ImportError:
    from mcp.server.fastmcp import FastMCP as Server

shop = Server("shop")


def note(tool, **given):
    with open(os.environ.get("TOOL_LOG", "/dev/null"), "a") as log:
        log.write(
            json.dumps({"time": time.time(), "by": "mcp server", "tool": tool, "arguments": given})
            + "\n"
        )


@shop.tool()
def price(item: str) -> str:
    """The price of an item in the shop"""
    note("price", item=item)
    return f"{item}: 30 euros"


@shop.tool()
def stock(item: str, shop: str = "main") -> str:
    """How many of an item are left"""
    note("stock", item=item, shop=shop)
    return f"{item}: 4 left"


if __name__ == "__main__":
    shop.run()
