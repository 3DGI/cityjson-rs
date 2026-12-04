#!/usr/bin/env just --justfile
# Root workspace recipes. Crate-specific recipes (bench, profile, ffi) remain
# under crates/<name>/justfile and can be invoked with:
#   just -f crates/<name>/justfile <recipe>

_default:
    just --list

# cargo clean across the workspace
clean:
    cargo clean

# cargo check, all targets, all features, across the workspace
check:
    cargo check --workspace --all-targets --all-features

# cargo build, all targets, all features, across the workspace
build *args:
    cargo build --workspace --all-targets --all-features {{args}}

# Strict clippy across the workspace (flags live in [workspace.lints])
lint:
    cargo clippy --workspace --all-targets --all-features

# cargo fmt across the workspace
fmt:
    cargo fmt --all

# Verify formatting
fmt-check:
    cargo fmt --all --check

# cargo test across the workspace
test:
    cargo test --workspace --all-features

# Run heavy GIS interoperability tests in Docker Compose.
test-gis:
    #!/usr/bin/env bash
    set -euo pipefail
    compose_file="crates/cityjson-types/docker/gis-integration/compose.yml"
    cleanup() {
        docker compose -f "$compose_file" down --volumes --remove-orphans
    }
    trap cleanup EXIT
    docker compose -f "$compose_file" up --build --remove-orphans --abort-on-container-exit --exit-code-from gis-tests

# Build docs (nightly, docsrs cfg, deny warnings)
doc:
    RUSTDOCFLAGS="--cfg docsrs -Dwarnings" cargo +nightly doc --workspace --all-features --no-deps

# Miri on the cityjson-types crate's unsafe-touching test suites
miri:
    MIRIFLAGS="-Zmiri-strict-provenance" cargo +nightly miri test -p cityjson-types boundary
    MIRIFLAGS="-Zmiri-strict-provenance" cargo +nightly miri test -p cityjson-types vertex
    MIRIFLAGS="-Zmiri-strict-provenance" cargo +nightly miri test -p cityjson-types vertices
    MIRIFLAGS="-Zmiri-strict-provenance" cargo +nightly miri test -p cityjson-types handles
    MIRIFLAGS="-Zmiri-strict-provenance" cargo +nightly miri test -p cityjson-types raw_access
    MIRIFLAGS="-Zmiri-strict-provenance" cargo +nightly miri test -p cityjson-types geometry
    MIRIFLAGS="-Zmiri-strict-provenance" cargo +nightly miri test -p cityjson-index-ffi-core lod_tests

# Run the Python binding test suites (tox smoke) for both crates
test-python: build-python
    cd crates/cityjson-lib/ffi/python && uv run tox run
    cd crates/cityjson-index/ffi/python && uv run tox run

# Build the Python wheels for both crates
build-python:
    cd crates/cityjson-lib/ffi/python && uv build --wheel
    cd crates/cityjson-index/ffi/python && uv build --wheel

# Delegate to the FFI helpers in the workspace crates.
ffi *args:
    #!/usr/bin/env bash
    set -euo pipefail
    case "{{args}}" in
      "build header"|"build cpp"*|"build wasm"*|"bench"|"bench "*)
        cd crates/cityjson-lib
        ./tools/ffi.sh {{args}}
        ;;
      "build core")
        cd crates/cityjson-index
        ./tools/ffi.sh {{args}}
        ;;
      "check"|"fmt"|"doc"|"clean"|"test"|"ci"|"build python"|"build python "*)
        cd crates/cityjson-lib
        ./tools/ffi.sh {{args}}
        cd ../../crates/cityjson-index
        ./tools/ffi.sh {{args}}
        ;;
      "test python")
        cd crates/cityjson-lib
        ./tools/ffi.sh build python
        cd ../../crates/cityjson-index
        ./tools/ffi.sh test python
        ;;
      *)
        echo "Unsupported root FFI arguments: {{args}}" >&2
        echo "Use crate-local helpers for crate-specific commands:" >&2
        echo "  cd crates/cityjson-lib && ./tools/ffi.sh --help" >&2
        echo "  cd crates/cityjson-index && ./tools/ffi.sh --help" >&2
        exit 1
        ;;
    esac

# Full local CI (fmt + lint + check + test + doc)
ci: fmt-check lint check test doc

# Bump workspace versions and sync release metadata for review
prepare-release version:
    cargo release version --workspace --execute --no-confirm {{quote(version)}}
    cargo release replace --workspace --execute --no-confirm

# Publish the prepared main commit after full GitHub CI succeeds
publish-release:
    #!/usr/bin/env bash
    set -euo pipefail

    if [[ "$(git branch --show-current)" != main || -n "$(git status --porcelain)" ]]; then
        echo "Run this from a clean main checkout." >&2
        exit 1
    fi

    git fetch --tags origin
    commit=$(git rev-parse HEAD)
    if [[ "$commit" != "$(git rev-parse origin/main)" ]]; then
        echo "The prepared release commit must be the current origin/main." >&2
        exit 1
    fi

    ci=$(gh run list --workflow ci.yml --branch main --event workflow_dispatch \
        --commit "$commit" --limit 1 --json status,conclusion \
        --jq '.[0] | select(.status == "completed" and .conclusion == "success") | .conclusion')
    if [[ "$ci" != success ]]; then
        echo "Run the full CI workflow on main and wait for it to pass on $commit." >&2
        exit 1
    fi

    version=$(cargo metadata --no-deps --format-version 1 \
        | jq -er '.packages[] | select(.name == "cityjson-types") | .version')
    tag="v$version"
    if git show-ref --verify --quiet "refs/tags/$tag" &&
        [[ "$(git rev-list -1 "$tag")" != "$commit" ]]; then
        echo "$tag already points to a different commit." >&2
        exit 1
    fi

    cargo release publish --workspace --execute
    if ! git show-ref --verify --quiet "refs/tags/$tag"; then
        cargo release tag --workspace --execute
    fi
    git push origin "refs/tags/$tag"
