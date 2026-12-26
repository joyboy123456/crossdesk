#!/usr/bin/env bash
set -euo pipefail
base="$HOME/crossdesk-ci"
mkdir -p "$base/out"
docker compose -f "$base/ops/compose.yaml" exec -T controller cat /var/jenkins_home/secrets/crossdeskBuildToken |
    docker run --rm -i --network crossdesk-ci_default --user "$(id -u):$(id -g)" \
        -v "$base/ops/build.py:/ci/ops/build.py:ro" \
        -v "$base/source:/ci/source" -v "$base/out:/ci/out" \
        crossdesk-agent:local python3 /ci/ops/build.py "$1" "$2" "$3"
