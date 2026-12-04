#!/bin/bash

# Check latest versions of GitHub Actions

echo "Checking latest versions of GitHub Actions..."

actions=(
  "actions/checkout"
  "dtolnay/rust-toolchain"
  "Swatinem/rust-cache"
  "extractions/setup-just"
  "actions/setup-python"
  "pypa/cibuildwheel"
  "actions/upload-artifact"
  "actions/download-artifact"
  "pypa/gh-action-pypi-publish"
)

for action in "${actions[@]}"; do
  echo ""
  echo "=== $action ==="
  curl -s "https://api.github.com/repos/$action/releases/latest" | jq -r '.tag_name // "Not found"'
done
