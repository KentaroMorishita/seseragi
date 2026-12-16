#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
mode="${1:?expected build or verify}"
shift
images="$(bun -p '
  const { imageDigest, imageRepositories } = require("./scripts/linux-native-contract.json")
  imageRepositories.map((repository) => `${repository}@${imageDigest}`).join("\n")
')"
bun_binary="$(command -v bun)"
args=(run --rm --platform linux/amd64 -v "$PWD:/workspace" -v "$bun_binary:/usr/local/bin/bun:ro" -w /workspace)
if [[ "$mode" == build ]]; then
  args+=(-v "$(rustc --print sysroot):/opt/rust:ro")
elif [[ "$mode" != verify ]]; then
  echo 'expected build or verify' >&2
  exit 2
fi

# A registry can refuse a pull for a while, as Docker Hub does at its rate
# limit. Every repository serves the image with the pinned digest, so any will
# do. Pulling apart from the run keeps a failed build from being retried.
engine="${CONTAINER_ENGINE:-docker}"
pull_image() {
  local attempt candidate
  for attempt in 1 2 3; do
    if [[ "$attempt" != 1 ]]; then
      sleep "${LINUX_NATIVE_PULL_RETRY_SECONDS:-60}"
    fi
    while IFS= read -r candidate; do
      if "$engine" pull --platform linux/amd64 "$candidate" >&2 </dev/null; then
        image="$candidate"
        return 0
      fi
      echo "could not pull $candidate (attempt $attempt of 3)" >&2
    done <<< "$images"
  done
  return 1
}
image=
if ! pull_image; then
  echo 'could not pull the pinned Linux image from any repository' >&2
  exit 1
fi

"$engine" "${args[@]}" --pull=never "$image" bash scripts/linux-native-container.sh "$mode" "$@"
