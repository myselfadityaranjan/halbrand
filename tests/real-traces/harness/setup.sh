#!/bin/bash
# Installs everything in a throwaway Linux machine, side by side. Each part writes logs/setup-<part>.log.
[ "$(uname)" = Linux ] || { echo "Only for a Linux machine that you throw away" >&2; exit 1; }
cd "$(dirname "$0")" || exit 1
mkdir -p bin venvs node src logs plays homes data versions
export PATH=$HOME/.local/bin:$PATH UV_LINK_MODE=copy
command -v uv > /dev/null || curl -LsSf https://astral.sh/uv/0.9.7/install.sh | sh > logs/setup-uv.log 2>&1

# The makers' own services are out of reach in this machine, so no question can go there by mistake.
for host in api.openai.com chatgpt.com ab.chatgpt.com generativelanguage.googleapis.com cloudcode-pa.googleapis.com aiplatform.googleapis.com \
  play.googleapis.com api.anthropic.com api.lmnr.ai opencode.ai; do
  grep -q " $host\$" /etc/hosts || echo "127.0.0.1 $host" | sudo tee -a /etc/hosts > /dev/null
done

venv() { # name, version of Python, packages
  name=$1 python=$2; shift 2
  uv venv -q --python "$python" "venvs/$name" && uv pip install -q --python "venvs/$name/bin/python" "$@" \
    && uv pip freeze --python "venvs/$name/bin/python" > "versions/$name.txt" && echo "$name ready"
}
collector() {
  file=otelcol-contrib_0.167.0_linux_amd64.tar.gz
  from=https://github.com/open-telemetry/opentelemetry-collector-releases/releases/download/v0.167.0
  curl -sfL -o "bin/$file" "$from/$file" || return
  # the digest that GitHub shows for this file
  echo "d18d46290e760f6bdd3bed1a5d867e3431609532f429976d70082f37418872b8  bin/$file" | sha256sum -c - || return
  tar -xzf "bin/$file" -C bin otelcol-contrib && rm "bin/$file" && bin/otelcol-contrib --version
}
javascript() {
  cp aisdk_runs.mjs node/ && cd node || return
  [ -f package.json ] || echo '{"private": true, "type": "module"}' > package.json
  npm install --no-fund --no-audit --save-exact ai@7.1.23 @ai-sdk/otel@1.0.214 @ai-sdk/openai-compatible@3.0.112 @ai-sdk/mcp@2.0.122 zod@4.6.7 \
    @opentelemetry/api@1.10.0 @opentelemetry/sdk-node@0.303.0 @opentelemetry/auto-instrumentations-node@0.85.0 \
    @openai/codex@0.180.0 @google/gemini-cli@0.74.1 opencode-ai@1.19.6 && npm ls --depth 0 > ../versions/node.txt; echo "javascript ready"
}
swe_agent() {
  git clone -q --depth 1 --branch v1.1.0 https://github.com/SWE-agent/SWE-agent src/SWE-agent
  venv swe 3.12 -e src/SWE-agent pip
}
only=$1
part() { name=$1; shift; [ -n "$only" ] && [ "$only" != "$name" ] && return; { time "$@"; } > "logs/setup-$name.log" 2>&1 & }
part collector collector
part javascript javascript
part swe swe_agent
part inspect venv inspect 3.12 inspect-ai==0.3.299 openai==3.77.0 mcp==2.4.1
part mini2 venv mini2 3.12 mini-swe-agent==2.4.7 datasets
part mini3 venv mini3 3.12 mini-swe-agent==3.1.0 datasets
part openhands venv openhands 3.12 openhands-sdk==1.73.1 openhands-tools==1.73.1 lmnr==0.7.67
part otel venv otel 3.12 opentelemetry-sdk opentelemetry-exporter-otlp-proto-http mcp==2.4.1
command -v docker > /dev/null && part harbor venv harbor 3.12 harbor==0.32.0
# one part only: bash setup.sh collector
wait
tail -n 5 logs/setup-*.log
echo "SETUP ENDED"
