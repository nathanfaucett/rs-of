#!/usr/bin/env bash
# Measures browser File System sync in the checkout at the current directory.
# Usage: measure-browser-sync.sh OUTPUT_DIRECTORY
# Run it once in a checkout of cb12a103 (before) and once in a checkout of the change (after), on
# the same idle host. Then compare the metrics in both output directories.
set -euo pipefail
output=$(realpath -m "$1")
load=$(cut -d' ' -f1 /proc/loadavg)
if awk -v load="$load" 'BEGIN { exit !(load > 1) }'; then
  echo "Load is $load. Measure on an idle host." >&2
  exit 1
fi
mkdir -p "$output"
git rev-parse HEAD >"$output/commit"
cargo build --locked -p unified-server
cd apps/logger
for run in 1 2 3; do
  PLAYWRIGHT_JSON_OUTPUT_NAME="$output/run-$run.json" pnpm exec playwright test \
    --config playwright.sync.config.ts --reporter=json \
    --grep "many small files after a disconnect|selects incremental revisions"
done
cd "$output"
node -e '
const { readFileSync, writeFileSync } = require("node:fs");
const metrics = [1, 2, 3].map((run) => {
  const found = {};
  const visit = (suite) => {
    for (const child of suite.suites ?? []) visit(child);
    for (const spec of suite.specs ?? [])
      for (const test of spec.tests)
        for (const result of test.results)
          for (const { name, body } of result.attachments)
            if (name.endsWith("-metrics") && body)
              found[name] = JSON.parse(Buffer.from(body, "base64").toString());
  };
  visit(JSON.parse(readFileSync(`run-${run}.json`, "utf8")));
  return found;
});
writeFileSync("metrics.json", JSON.stringify(metrics, null, 2));
'
echo "Metrics: $output/metrics.json"
