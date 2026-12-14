# Package reference pagination in building_surfaces

**Split the first-page and continuation queries in `CityIndex::package_ref_page_after_record_id`.** On a copy of the full production index, the optional cursor predicate caused SQLite 3.45.1 to scan the packages table. A direct primary-key comparison reduced the median time for the last 1,000 rows from 1,075 ms to 3.37 ms. The released Python API showed the same slowdown with increasing cursor position. The 0.12.2 candidate uses a primary-key seek for continuation pages. Production end-to-end performance remains unmeasured.

## Local verification on 14 December 2026

Bundled SQLite 3.50.2 reported `SEARCH p USING INTEGER PRIMARY KEY (rowid>?)` and 310 progress callbacks for both cursor depths. Release-mode Python wheels traversed the same synthetic CityJSONSeq index with 500,003 consecutive IDs, one path, and a box for every package. Each row below reports medians across three runs. Page samples cover the first, middle and last 100 full pages. Total time includes path resolution, checking IDs and hashing ordered ID/path pairs.

| Wheel | Early / middle / late page (ms) | All reference fetches (s) | Paths (s) | Total (s) |
| --- | --- | --- | --- | --- |
| 0.12.1 | 3.52 / 6.82 / 10.04 | 3.50 | 1.70 | 5.30 |
| 0.12.2 | 2.73 / 2.80 / 2.77 | 1.60 | 1.59 | 3.27 |

All six runs produced SHA-256 `baa773d79daadf4b27a3924467d0198ce60f358e97b9f706da71856fc4af911e`. These local results exclude reindexing and geometry reads.

## Production evidence

On 14 December 2026, run `d2f2332e-6347-4b29-9186-a8aad6b35807` on gilfoyle used cityjson-index 0.12.1. The index held 11,284,925 packages from 11,674 files and occupied 14.2 GB. The step started at 09:57:44 CET. The main process accumulated 8.61 TB of logical reads in the following 93-minute observation window.

| Time (CET) | Cumulative Linux `rchar` (TB) | RSS (GiB) |
| --- | ---: | ---: |
| 10:29:57 | 0.632 | 6.03 |
| 10:37:46 | 1.325 | 6.81 |
| 11:31:02 | 6.230 | 9.46 |
| 12:03:13 | 9.242 | 10.46 |

At the last sample, 2 h 05 min after step start, Dagster still reported STARTED. The only child processes were log helpers. No calculation workers or output directory were visible.

SQLite `dbstat` on the backup measured 414,363 pages (1,697,230,848 bytes) for the packages table alone. Assuming uniform row density and one prefix scan per page request, 11,285 requests would read roughly 5,642 full-table equivalents, or 9.58 TB. The observed volume is consistent with that scale. This model cannot establish an exact cursor position or completion time.

These counters cover the whole process, including cached reads and earlier stages. They cannot establish disk traffic or attribute reads to one query. The deployed `_build_surfaces` loop retrieves 1,000 references at a time, resolves paths and fills two dictionaries before launching workers. Worker concurrency cannot accelerate this loop.

## Parallel phase observed on 14 December 2026

By 13:09 CET four calculation workers were active, each consuming about one CPU core. At 13:10 the host was 86–88% CPU idle with negligible I/O wait. Each worker opens its own index. For CityJSONSeq, `read_package(ref)` looks up `packages.id = ?1` and reads the relevant file range. This path does not use the continuation query. More workers can increase memory and cache pressure, but cannot accelerate the preceding serial traversal.

| CET | Queue feeder writes | Parent PSS (GiB) |
| --- | ---: | ---: |
| 13:11:18 | 200,099 | 43.6 |
| 14:38:33 | 818,548 | 66.4 |
| 15:01:57 | 977,159 | 72.2 |

The Linux feeder thread's `syscw` approximates dispatch because calls are small and each task covers one building. The last interval averaged about 113 dispatches/s. At the final sample the counter represented roughly 8.7% of package count. Retries, split writes, skipped buildings and queued tasks can affect this proxy. Only application instrumentation can count successful results reliably.

Worker PSS was about 10.9 GiB each at 14:38. Parent proportional set size (PSS) grew by roughly 29 GiB over the observation window. The application retains futures and collects decoded features before writing tiles. This warrants separate memory profiling. The measurements do not distinguish individual allocation sources or predict peak memory reliably.

## Deterministic regression benchmark

The existing `bench-index` operation `full_scan_reference_iteration` times a complete 512-row-page traversal. Retain it for overall throughput. Isolate the regression with the regression test in [lib.rs](../../crates/cityjson-index/src/lib.rs). Run from the repository root.

```sh
cargo test -p cityjson-index --lib package_page_work_is_independent -- --nocapture
```

The test populates the real schema in memory with 100,000 fixed-width model IDs and identical bounding boxes. It calls the Rust API for 1,000 records after IDs 1,000 and 99,000 and verifies every returned ID. A test-only rusqlite progress handler counts callbacks every 100 virtual machine instructions. Fixture creation, source-path lookup, Python conversion, disk speed and scheduling are outside the comparison.

| Continuation predicate | Early ticks | Late ticks | Late / early |
| --- | ---: | ---: | ---: |
| Baseline nullable cursor, three runs | 380 | 4,300 | 11.32× |
| Direct comparison, isolated control | 310 | 310 | 1.00× |

The assertion requires nonzero early work and at most twice as much late work. It failed identically on all three baseline runs. The control changed only the continuation predicate in a temporary checkout. It proves sensitivity to prefix scans but does not handle the initial NULL cursor. Keep the two-branch fix described below. The test now runs by default alongside separate first-page coverage. No production data is required for this regression test. Retain the full-size backup for realistic latency and throughput measurements.

## Tracking issues

- [cityjson-rs #28](https://github.com/3DGI/cityjson-rs/issues/28) covers the query and regression test.
- [Tyler #165](https://github.com/3DGI/tyler/issues/165) covers extent and grid scans. Tyler uses 65,536-row pages. Its performance impact remains unmeasured.
- The pipeline issues cover [dependency adoption #629](https://github.com/3DBAG/3dbag-pipeline/issues/629), [bounded futures #630](https://github.com/3DBAG/3dbag-pipeline/issues/630), [tile flushing #631](https://github.com/3DBAG/3dbag-pipeline/issues/631), [worker memory #632](https://github.com/3DBAG/3dbag-pipeline/issues/632) and [progress reporting #633](https://github.com/3DBAG/3dbag-pipeline/issues/633).

## Full production index benchmark

On 14 December 2026 we used SQLite's online backup API with the source directory mounted read-only. The private copy on gilfoyle contains 14,210,097,152 bytes and all 11,284,925 packages. It resides on /fastssd, while production used /data. The backup preserves the database contents and scale. Disk placement, cache state and concurrent load can affect absolute timings.

Each sample requests 1,000 rows **after** the indicated record ID. The last sample covers the final 1,000 records. A traversal starting at the first ID would end with a partial page of 925.

| Cursor | Current SQL (ms) | Direct comparison (ms) | SQL speedup | Released API refs (ms) | Released API paths (ms) |
| ---: | ---: | ---: | ---: | ---: | ---: |
| 1,000 | 4.584 | 4.490 | 1.02× | 13.926 | 15.142 |
| 5,642,462 | 833.791 | 4.687 | 178× | 585.357 | 8.956 |
| 11,283,925 | 1,074.747 | 3.373 | 319× | 921.490 | 8.964 |

The SQL comparison used Python SQLite 3.45.1, one warm-up and three timed executions per query per cursor. The script alternated execution order, compared every returned row and reported medians. The API columns are single observations using the released cityjson-index 0.12.1 wheel. They separate fetching references from resolving paths. Path resolution stayed below 16 ms in these samples. Prioritize reference pagination.

The 319× figure applies only to the final SQL sample. The production backup still needs a candidate run and a full traversal comparison. Overall Dagster speedup remains unknown.

### Reproduce on gilfoyle

```sh
ssh gilfoyle
cd /fastssd/bdukai/cityjson-index-bench
cat README.md sql.txt api.txt
.venv/bin/python bench.py sql --repeat 3
.venv/bin/python bench.py api
```

The script uses nice 19. The SQL mode opens the copy read-only. The native API opens it read-write and runs schema setup. Keep the empty `dataset/layout.city.jsonl` for layout detection. No geometry files were copied. Do not rebuild this index or use it for geometry reads. Use a fresh copy for any candidate that changes schema.

For a release-mode candidate wheel built with the same dependencies, use a separate environment. Set `CANDIDATE_WHEEL` to its absolute path on gilfoyle. Run the full scans sequentially in a quiet window. The baseline may take hours.

```sh
~/.local/bin/uv venv --python /usr/bin/python3 .candidate
~/.local/bin/uv pip install --python .candidate/bin/python "$CANDIDATE_WHEEL"
.candidate/bin/python bench.py api > api-candidate.txt
time .venv/bin/python bench.py full > full-baseline.txt
time .candidate/bin/python bench.py full > full-candidate.txt
```

## Diagnosis and Rust fix

At revision `b7131e8`, [CityIndex::package_ref_page_after_record_id](../../crates/cityjson-index/src/lib.rs#L1398) already receives a keyset cursor. The caller passes the previous page's last record ID. There is no OFFSET. The nullable predicate prevents a primary-key range seek in the observed plan.

| Predicate | Observed packages plan |
| --- | --- |
| `(?1 IS NULL OR p.id > ?1)` | `SCAN p` |
| `p.id > ?1` | `SEARCH p USING INTEGER PRIMARY KEY (rowid>?)` |

Both plans use the same R*Tree virtual table left join. With the scan plan, each continuation can revisit the entire prefix before returning the next page. Across 11,285 nonempty pages that implies approximately 63.7 billion skipped rows, plus a possible final scan to discover the empty page. At fixed page size this work grows quadratically. A range seek skips the prefix.

The implementation branches on `after_record_id` in Rust before preparing the statement. It shares the existing projection and left join, with these two fixed SQL endings and matching parameter bindings.

| Rust case | SQL ending | Bindings |
| --- | --- | --- |
| `None` | `ORDER BY p.id LIMIT ?1` | `params![limit]` |
| `Some(id)` | `WHERE p.id > ?1 ORDER BY p.id LIMIT ?2` | `params![id, limit]` |

Keep the zero-limit error, strict ascending order, nullable bounding boxes and existing row decoder. Avoid a sentinel ID or cursor arithmetic. This requires no new index, schema migration, API change or production reindex.

### Acceptance checks and follow-up

1. Extend [normalized API tests](../../crates/cityjson-index/tests/normalized_api.rs) for empty input, page size one, sparse IDs, a cursor in a gap, missing boxes, exact and partial pages, a cursor at or beyond the last ID and zero limit. Compare concatenated records and paths against an ordered reference, including duplicates in path lookups.
2. Capture the SQLite version and continuation plan through the Rust connection. Verify a primary-key range search. A scan on the first page is expected. Avoid assertions tied to exact planner text across SQLite versions.
3. Check all 11,284,925 records, compare early and late latency and measure total elapsed time. The existing full script checks monotonic IDs, path counts and total count. Add a streaming digest of ordered IDs and paths to compare content across builds.
4. Profile dictionary insertion, adjacency lookup, worker execution and peak RSS separately. Log progress every 100 pages. If path resolution becomes material, inspect `package_locations_for_record_ids`, which batches IDs but fetches bounding boxes and other columns again.
5. Investigate similar nullable predicates in `cityobject_ref_page_after_record_id`, `query_package_refs_page` and `query_cityobject_refs_page` separately. Spatial selectivity can change the best plan. Keep the initial fix scoped to the measured package traversal.

## Reproduce the query plan and latency

Save the following as `/tmp/bench_refs.py`. Use Python 3 with SQLite R*Tree enabled. The fixture runs in memory and needs no production data. It preserves the relevant primary key, bounding-box join and projection, with named parameters for Python compatibility.

```python
import sqlite3, statistics, sys, time

n = int(sys.argv[1])
db = sqlite3.connect(":memory:")
print(sqlite3.sqlite_version, n)
db.executescript("""
CREATE TABLE packages(id INTEGER PRIMARY KEY, model_id TEXT, package_type TEXT);
CREATE VIRTUAL TABLE package_bbox USING rtree(
    package_id,min_x,max_x,min_y,max_y,min_z,max_z);
WITH RECURSIVE seq(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM seq WHERE i < %d)
INSERT INTO packages SELECT i, 'building-' || i, 'CityJSONFeature' FROM seq;
INSERT INTO package_bbox SELECT id,id,id+1,0,1,0,1 FROM packages;
""" % n)
sql = """
SELECT p.id,p.model_id,p.package_type,b.min_x,b.max_x,b.min_y,b.max_y,b.min_z,b.max_z
FROM packages AS p LEFT JOIN package_bbox AS b ON b.package_id=p.id
WHERE {} ORDER BY p.id LIMIT :size
"""
queries = [sql.format(test) for test in ("(:cursor IS NULL OR p.id > :cursor)", "p.id > :cursor")]
for q in queries:
    print([r[3] for r in db.execute("EXPLAIN QUERY PLAN " + q, dict(cursor=n//2, size=1000))])
for cursor in (1000, n//2, n-1000):
    args = dict(cursor=cursor, size=1000)
    expected = db.execute(queries[0], args).fetchall()
    assert len(expected) == 1000
    samples = [[], []]
    for i in range(8):
        for j in (i % 2, 1 - i % 2):
            start = time.perf_counter_ns()
            rows = db.execute(queries[j], args).fetchall()
            elapsed = (time.perf_counter_ns() - start) / 1e6
            assert rows == expected
            if i:
                samples[j].append(elapsed)
    print(cursor, *(round(statistics.median(s), 2) for s in samples))
```

```sh
python3 /tmp/bench_refs.py 100000
python3 /tmp/bench_refs.py 500000
```

Each output row gives the cursor, current median milliseconds and direct-comparison median milliseconds. The test alternates execution order, discards one warm-up per query and checks all 1,000 returned rows for equality on each run.

| Packages | Cursor | Optional cursor (ms) | Direct comparison (ms) |
| ---: | ---: | ---: | ---: |
| 100,000 | 1,000 | 0.95 | 0.93 |
| 100,000 | 50,000 | 1.41 | 0.93 |
| 100,000 | 99,000 | 1.98 | 0.97 |
| 500,000 | 1,000 | 0.96 | 0.94 |
| 500,000 | 250,000 | 3.42 | 0.96 |
| 500,000 | 499,000 | 6.23 | 0.95 |

The plans changed from `SCAN p` to `SEARCH p USING INTEGER PRIMARY KEY (rowid>?)`. The R*Tree join plan stayed the same. The fixture excludes file I/O, Python bindings, path resolution and building geometry.

## Portable full traversal for another dataset

Use a disposable, already indexed CityJSONSeq dataset with at least 500,000 packages. Run this from an environment with the baseline cityjson-index 0.12.1 wheel, then repeat with the candidate release wheel on the same dataset. Pass the dataset directory containing `.cityjson-index.sqlite` as the first argument. Exclude index construction from timing.

```python
import hashlib, sys
from time import perf_counter
from cityjson_index import OpenedIndex

with OpenedIndex.open(sys.argv[1]) as idx:
    cursor = None
    count = 0
    digest = hashlib.sha256()
    start = perf_counter()
    while True:
        t0 = perf_counter()
        refs = idx.package_ref_page_after_record_id(cursor, 1000)
        t1 = perf_counter()
        if not refs:
            break
        paths = idx.package_source_paths(refs)
        t2 = perf_counter()
        assert len(paths) == len(refs)
        for ref, path in zip(refs, paths, strict=True):
            assert cursor is None or ref.record_id > cursor
            cursor = ref.record_id
            digest.update(f"{cursor}\t{path}\n".encode())
        count += len(refs)
        print(count, cursor, (t1-t0)*1000, (t2-t1)*1000)
    assert count == idx.feature_bounds_summary().package_count
    print(count, digest.hexdigest(), perf_counter() - start)
```

Capture stdout per run. Compare page and path times in the first, middle and last 100 pages across three warm runs. Record the linked SQLite version and query plans from the Rust connection. Check that late-page fetch times stay close to early-page times and total scan time scales approximately linearly with package count at fixed page size. Verify identical ordered IDs and paths across builds, including sparse IDs, missing boxes, the first page, partial last page and empty terminal page.
