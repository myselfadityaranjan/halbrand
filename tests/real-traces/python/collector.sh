#!/bin/sh
# Gets one release of the OpenTelemetry collector (with its file exporter) into WORK/otelcol.
set -eu
WORK=${WORK:-/work}
NAME=otelcol-contrib_0.167.0_linux_amd64.tar.gz
SUM=d18d46290e760f6bdd3bed1a5d867e3431609532f429976d70082f37418872b8
mkdir -p "$WORK/otelcol" && cd "$WORK/otelcol"
curl -sSfLO "https://github.com/open-telemetry/opentelemetry-collector-releases/releases/download/v0.167.0/$NAME"
echo "$SUM  $NAME" | sha256sum -c -
tar xzf "$NAME" otelcol-contrib && rm "$NAME"
