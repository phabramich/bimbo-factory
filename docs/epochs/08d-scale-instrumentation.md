# Epoch 8D — Scale Instrumentation & Benchmark Harness

Status: done (initial slice)

**Goal:** make render-plan and viewer scaling measurable before optimizing repeated family assets.

## Implemented slice

- Viewer HUD exposes current WebGL draw-call count beside mesh/instance/axis counts.
- Added `clients/viewer/scripts/bench-scale.mjs`:
  - creates a synthetic document with N non-overlapping walls;
  - measures batch compile time;
  - measures full BMBP response time/size;
  - edits one wall;
  - measures incremental BMBP diff response time/size and diff/full byte ratio.

## Usage

```bash
node clients/viewer/scripts/bench-scale.mjs \
  --server http://127.0.0.1:7331 \
  --doc scale-bench \
  --walls 500
```

The script intentionally uses ordinary public HTTP endpoints so its numbers include compile/projection/encoding costs rather than only in-memory microbenchmarks.

## Initial smoke result

10-wall local smoke: full plan 12,176 bytes, one-wall diff 1,396 bytes (`diffRatio` 0.1147). This is a correctness smoke, not a scaling claim; meaningful baseline runs should use hundreds/thousands of entities.

## Next 8D work

- Reuse this harness for repeated `FamilyInstance` populations.
- Add browser automation that records HUD draw calls before/after instancing.
- Implement `InstancedMesh` for repeated family assets with incremental ownership semantics.
