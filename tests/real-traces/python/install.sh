#!/bin/sh
# Puts every program into a virtual environment of its own. Only for a throwaway machine.
#   sh install.sh [NAME ...]
# With versions/NAME.txt the exact versions are used, else the newest ones, and the
# versions that were chosen are written to WORK/versions/NAME.txt.
set -u
[ "$(uname)" = Linux ] || { echo "Only for a Linux machine that you throw away" >&2; exit 1; }
WORK=${WORK:-/work}
HERE=$(cd "$(dirname "$0")" && pwd)
export UV_LINK_MODE=hardlink UV_CACHE_DIR=$WORK/uv-cache
OTLP="opentelemetry-sdk opentelemetry-exporter-otlp-proto-http"
mkdir -p "$WORK/venvs" "$WORK/versions"

packages() {
  case $1 in
    openai-agents-openinference) echo openai-agents openinference-instrumentation-openai-agents openinference-instrumentation-mcp ;;
    openai-agents-openllmetry) echo openai-agents traceloop-sdk "mcp<2" ;;  # its instrumentation of MCP fails with MCP 2
    openai-agents-official) echo openai-agents opentelemetry-instrumentation-genai-openai-agents ;;
    langgraph-official) echo langgraph langchain langchain-openai langgraph-swarm langchain-mcp-adapters opentelemetry-instrumentation-genai-langchain ;;
    langgraph-openinference) echo langgraph langchain langchain-openai langgraph-swarm langchain-mcp-adapters openinference-instrumentation-langchain openinference-instrumentation-mcp ;;
    langgraph-openllmetry) echo langgraph langchain langchain-openai langgraph-swarm langchain-mcp-adapters traceloop-sdk ;;
    langgraph-langsmith) echo langgraph langchain langchain-openai langgraph-swarm langchain-mcp-adapters "langsmith[otel]" ;;
    pydantic-ai) echo "pydantic-ai-slim[openai,mcp]" logfire ;;
    crewai-openinference) echo crewai "crewai-tools[mcp]" openinference-instrumentation-crewai openinference-instrumentation-openai openinference-instrumentation-mcp ;;
    crewai-openllmetry) echo crewai "crewai-tools[mcp]" traceloop-sdk ;;
    strands) echo "strands-agents[openai,otel]" ;;
    google-adk) echo "google-adk>=2.17" litellm mcp ;;
    agent-framework) echo agent-framework-core agent-framework-openai agent-framework-orchestrations opentelemetry-instrumentation-logging mcp tenacity ;;
    agno) echo agno openai mcp "fastmcp>=4,<5" openinference-instrumentation-agno ;;
    autogen) echo autogen-agentchat "autogen-ext[openai,mcp]" "mcp<2" ;;  # it fails with MCP 2
    llamaindex) echo llama-index-core llama-index-llms-openai-like llama-index-tools-mcp llama-index-observability-otel openinference-instrumentation-llama-index ;;
    smolagents) echo "smolagents[openai,mcp]" openinference-instrumentation-smolagents ;;
    *) echo "unknown: $1" >&2; return 1 ;;
  esac
}

ALL="openai-agents-openinference openai-agents-openllmetry openai-agents-official langgraph-official langgraph-openinference langgraph-openllmetry langgraph-langsmith pydantic-ai crewai-openinference crewai-openllmetry strands google-adk agent-framework agno autogen llamaindex smolagents"
for name in ${*:-$ALL}; do
  venv=$WORK/venvs/$name
  uv venv -q --clear --python 3.12 "$venv" || continue
  if [ -f "$HERE/versions/$name.txt" ]; then
    uv pip install -q --python "$venv/bin/python" -r "$HERE/versions/$name.txt" && echo "installed $name"
  else
    # shellcheck disable=SC2046
    uv pip install -q --prerelease if-necessary-or-explicit --python "$venv/bin/python" $OTLP $(packages "$name") && echo "installed $name"
  fi
  uv pip freeze -q --python "$venv/bin/python" > "$WORK/versions/$name.txt"
done
