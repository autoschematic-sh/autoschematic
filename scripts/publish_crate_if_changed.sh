set -euo pipefail

crate="${1:?Usage: $0 <crate-name> [cargo-token]}"
if [[ -n "${2:-}" ]]; then
  export CARGO_REGISTRY_TOKEN="$2"
fi

version=$(python3 -c 'import sys, tomllib; print(tomllib.load(sys.stdin.buffer)["package"]["version"])' < "$crate/Cargo.toml")
# Every Autoschematic crate name begins with "auto" and belongs to this sparse-index directory.
index=$(curl --fail --silent --show-error --retry 3 "https://index.crates.io/au/to/$crate")
if jq -es --arg version "$version" 'any(.[]; .vers == $version)' <<< "$index" >/dev/null; then
  echo "$crate $version is already published"
else
  cargo publish --locked --package "$crate"
fi
