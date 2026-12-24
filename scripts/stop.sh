#!/bin/bash
set -euo pipefail
source "$(cd "$(dirname "$0")" && pwd)/common.sh"
find_docker
load_config
export WEBUI_SECRET_KEY=unused-for-stop-or-logs
compose stop
echo 'Anamnesis backend stopped. All data and volumes preserved. Ollama and Docker Desktop remain running.'
