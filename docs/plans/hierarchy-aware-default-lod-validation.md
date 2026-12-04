# Plan: Validate default LoDs without rejecting structural ancestors

## Problem

An exact default LoD currently creates a requirement for every type in
`retained_types`. A package with a geometry-less `Building` and a
`BuildingPart` containing matching geometry therefore reports a missing LoD
for `Building`, and `ensure_requested_lods_available` rejects the package.
Python's `PackageFilterSummary` repeats the same check.

Structural CityObjects must remain in the filtered model to preserve its
hierarchy. Their presence alone must not create an exact-LoD requirement.

## Intended behavior

- Apply exact default-LoD availability checks to retained types that own
  geometry before LoD filtering. A geometry-less ancestor does not require
  its own copy of the descendant's LoDs.
- Keep each geometry's LoD attributed to its owning type. Do not copy
  `BuildingPart` availability onto `Building` or propagate type overrides
  through the hierarchy.
- Continue validating every explicit `lods_by_type` exact selection, including
  an override for an absent type or a geometry-less parent. An explicit
  `Building` override still requires geometry owned by `Building`.
- A type owning geometry without a LoD remains eligible for default-LoD
  validation and reports the requested values as unavailable. This prevents
  missing LoD metadata from bypassing validation.
- Preserve geometry selection, structural ancestors, parent/child links,
  `retained_types`, and the existing `All` and `Highest` behavior.
- Continue reporting every unavailable exact value alongside the available
  values, with availability combined across packages and independently of
  merge order.

## Implementation

### 1. Represent eligibility through the existing availability map

In `filter_diagnostics` in `crates/cityjson-index/src/lib.rs`, create an
`available_lods` entry when a retained CityObject owns an existing geometry,
before checking whether that geometry has a LoD. Populate the set with its
LoDs as today. Objects with no geometry, including an empty geometry list,
do not introduce a map entry solely by being retained.

Document the resulting map semantics:

- Missing key: no geometry owned by that retained type was observed.
- Empty set: geometry was observed, but it provided no LoD values.
- Nonempty set: the LoDs observed on that type's geometry.

This provides the necessary distinction in reports and summaries without
adding a Rust field or changing the C ABI layout. Confirm that Rust report
merging, C map conversion, Python native conversion, and Python summary
merging all preserve entries with empty sets.

### 2. Use the same eligibility rule for diagnostics and validation

Generate default exact-LoD missing diagnostics only for types present in
`available_lods`. Retain diagnostics for explicit exact overrides on retained
types even when those types own no geometry.

In `PackageFilterReport::ensure_requested_lods_available`, build candidate
types from `available_lods.keys()` plus `filter.lods_by_type.keys()`. Resolve
each type's override or default and compare every requested exact value
against that type's combined availability. Keep empty-selection validation
and aggregated error details.

In Python `PackageFilterSummary.requested_lod_failures`, use the same union
of availability keys and explicit override keys. `ensure_requested_lods_available`
continues to format and raise those failures. Keep summary merging consistent
with the Rust reports, including empty availability entries.

### 3. Add regression coverage

Extend `crates/cityjson-index/tests/normalized_api.rs` and
`crates/cityjson-index/ffi/python/tests/test_api.py`, reusing the existing
shared-child fixtures and setting the requested LoD to the fixture's actual
geometry LoD.

Cover these cases in Rust and Python:

1. A geometry-less `Building` parent with matching `BuildingPart` geometry
   passes exact default validation, both with no type restriction and with
   `cityobject_types` selecting `Building`. Verify that the output retains
   the parent, child, their relationship, and matching geometry, and that
   diagnostics contain no missing entry for the structural parent.
2. A default selection containing one available and multiple unavailable
   values reports all unavailable values for `BuildingPart`, together with
   its available LoDs, without a spurious `Building` failure.
3. An explicit exact override on the geometry-less parent still fails.
   An override for an absent type also still fails.
4. A parent owning its own geometry remains subject to its own default
   requirement; matching descendant geometry cannot satisfy it.
5. Geometry with no LoD produces an empty availability entry and fails an
   exact default requirement. Test empty-key preservation through C/Python
   conversion and summary merging.
6. Across multiple hierarchical packages, complementary available values
   satisfy the selection after merging in either order. Values absent from
   every package remain failures, and ancestors remain structural only.

Keep the existing tests for empty exact selections, multiple matches, and
`All`/`Highest` as regression coverage. Add a focused C FFI test confirming
that a structural parent does not acquire a missing diagnostic and that an
empty availability entry survives report conversion.

### 4. Document and validate

- Update Rust API documentation, the index README, Python README, and
  changelog to describe default eligibility, explicit override behavior, and
  the missing-key versus empty-set distinction.
- Run `just ci` and `just test-python` from the workspace after implementation.
- If implementing the fix changes unsafe conversion code, extend the relevant
  memory-safety coverage and run `just miri` as required by repository guidance.
- Record actual check results and any environment blocker; a direct Python
  test run does not substitute for the required wheel-based check.

## Acceptance

The shared-child regression passes in Rust and the installed Python wheel,
the output hierarchy remains intact, and diagnostics and merged validation
agree on eligible types. All requested values still require availability on
their applicable owning types, including explicit overrides and geometry
without LoD metadata. Required checks pass with the new regression coverage.
