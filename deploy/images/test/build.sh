#!/usr/bin/env bash
# CR-124: builds the four test-stack images (03-hld-test.md §2) with the repo root
# as context and tags them <name>:test. Removes, prunes or retags nothing else.
#
# Usage: bash deploy/images/test/build.sh
set -euo pipefail

cd "$(dirname "${BASH_SOURCE[0]}")/../../.."

for name in toolaah-core toolaah-wa-bridge toolaah-ai-adapter toolaah-gowa-stub; do
  echo "== build $name:test"
  docker build -f "deploy/images/test/$name.Dockerfile" -t "$name:test" .
done
