#!/usr/bin/env bash
# SPDX-License-Identifier: Apache-2.0

# Run from the checkout root. Build natively on each host.
set -euo pipefail
if [[ "$1" == merge ]]; then
  empty_config=$(mktemp -d)
  trap 'rm -rf "$empty_config"' EXIT
fi
images=$(jq -er '.[] | [.name, .context] | @tsv' tests/workload/images.json)
while IFS=$'\t' read -r name context; do
  local_image="openshell/e2e-$name:dev"
  case "$1" in
    archive|build)
      args=()
      if [[ "$name" == python ]]; then
        args+=(--build-arg "PYTHON_VERSION=$(cat .python-version)")
      fi
      docker build --platform "linux/$2" "${args[@]}" --tag "$local_image" "$context"
      if [[ "$1" == archive ]]; then
        mkdir -p artifacts/images
        docker save --output "artifacts/images/openshell-e2e-$name-dev.tar" "$local_image"
      fi
      ;;
    push)
      ref="ghcr.io/ai-openshell/openshell/e2e-$name:$2-$3"
      docker tag "$local_image" "$ref"
      docker push "$ref"
      ;;
    merge)
      ref="ghcr.io/ai-openshell/openshell/e2e-$name:$2"
      # Preserve the image used by previously distributed binaries on reruns.
      if error=$(docker buildx imagetools inspect --raw "$ref" 2>&1 >/dev/null); then
        echo "Keeping published $ref"
      elif [[ "$error" == *"$ref: not found"* || "$error" == *"manifest unknown"* ]]; then
        docker buildx imagetools create -t "$ref" "$ref-amd64" "$ref-arm64"
      else
        echo "$error" >&2
        exit 1
      fi
      # New GHCR packages may need an owner to set visibility to public.
      docker --config "$empty_config" buildx imagetools inspect --raw "$ref" |
        jq -e '[.manifests[].platform | select(.os == "linux").architecture] |
          contains(["amd64", "arm64"])'
      ;;
    *) exit 2 ;;
  esac
done <<< "$images"
