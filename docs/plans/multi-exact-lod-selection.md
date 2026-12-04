# Plan: Select multiple exact LoDs in cityjson-index

## Summary

Extend `cityjson-index` filtering so a caller can retain more than one exact LoD for a CityObject type. Tyler will use this API to pass the values supplied by repeated `--lod-*` flags. This plan covers the cityjson-rs side of the change.

## API and filtering changes

- Change the Rust variant from `LodSelection::Exact(String)` to `LodSelection::Exact(Vec<String>)`. This is a public API change; update all cityjson-rs call sites and examples. Use a vector because LoD values are supplied at runtime and callers can pass the CLI-parsed values directly.
- Require the exact-LoD vector to be nonempty. Return a clear error for an empty selection rather than silently selecting no geometry.
- Match a geometry when its LoD equals any requested value. Leave `All` and `Highest` selection behavior unchanged.
- Update `MissingLodSelection` and filter-report construction/merging so diagnostics retain all requested LoDs that are unavailable for each CityObject type. `ensure_requested_lods_available` must fail if any requested value is unavailable and report the unavailable values together with the available LoDs.

## Bindings and documentation

- Update the C ABI representation and conversion code to carry a list of exact-LoD strings; update the C header and FFI contract tests to match.
- Update the Python `LodSelection.Exact` wrapper to accept a sequence of LoD strings, and update native conversion, diagnostics, examples, and Python API tests.
- Update the `cityjson-index` README/API examples and changelog for the new multiple-value selection and the changed Rust/Python signatures.

## Tests and acceptance

- Update existing Rust filter tests for one and multiple exact matches, unavailable values, an empty selection, and unchanged `All`/`Highest` defaults.
- Update existing C and Python FFI tests for multiple exact values and aggregated missing-LoD diagnostics.
- Run `just ci` and `just test-python` from the cityjson-rs workspace, as required for changes to `cityjson-index`.
