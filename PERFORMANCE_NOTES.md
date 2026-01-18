# Performance Analysis & Optimization Notes

## Problem We Solved

Under high load (20k+ concurrent connections), the proxy experienced severe latency spikes (500ms → 6000ms+), appearing "dead" to clients with ~6-7s timeout thresholds.

## Root Cause

**The semaphore was released too early.**

We limited TCP connect attempts (4000 permits), but released the permit immediately after TCP connect succeeded. This allowed thousands of connections to pile up waiting for TTFB (Time to First Byte) from the upstream provider.

```
BEFORE (broken):
┌─────────────────┐   ┌────────────────────────────────────┐
│ TCP Connect     │   │ CONNECT Handshake (UNBOUNDED!)     │
│ Semaphore: 4000 │   │ → 6500 connections piling up       │
└────────┬────────┘   └────────────────────────────────────┘
         │
    RELEASE HERE (too early!)
```

## Solution (v4.4)

Hold the permit until TTFB (first byte received), not just TCP connect:

```
AFTER (fixed):
┌──────────────────────────────────────────────────────────┐
│ TCP Connect → CONNECT send → Wait for TTFB               │
│ Semaphore: 1000 permits (held entire duration)           │
└──────────────────────────────────────────────────────────┘
                                                    │
                                               RELEASE HERE
```

## Test Results (Before Fix)

| Metric | Value |
|--------|-------|
| Requests processed | 73,807 |
| `upstream_read_timeout` | 1,675 (2.3%) |
| TTFB average | 610ms |
| Peak estab sockets | ~6,500 |
| Peak TIME_WAIT | 21,187 |
| TCP retransmits | 60k-200k per 3s |

## Configuration Reference

```rust
// src/proxy.rs
const MAX_CONCURRENT_HANDSHAKES: usize = 1000;  // Start here, tune based on results
const HANDSHAKE_ACQUIRE_TIMEOUT_SECS: u64 = 5;  // Fail fast if queue full
const TCP_CONNECT_TIMEOUT_SECS: u64 = 5;        
const UPSTREAM_READ_TIMEOUT_SECS: u64 = 10;     
```

## Key Metrics to Monitor

1. **`nexus_proxy_semaphore_permits_in_use`** - Should not be at max constantly
2. **`nexus_proxy_provider_ttfb_seconds`** - p95/p99 should be <2s
3. **`nexus_proxy_provider_errors_by_type_total{type="upstream_read_timeout"}`** - Should be near 0

## Tuning Guide

| Symptom | Adjustment |
|---------|------------|
| High semaphore wait times | Increase `MAX_CONCURRENT_HANDSHAKES` |
| High TTFB timeouts | Decrease `MAX_CONCURRENT_HANDSHAKES` (upstream overloaded) |
| Requests rejected (503) | Increase `HANDSHAKE_ACQUIRE_TIMEOUT_SECS` |
| Slow recovery | Decrease `HANDSHAKE_ACQUIRE_TIMEOUT_SECS` |

## Key Learnings

1. **Semaphore scope matters** - Limiting only part of the critical path is ineffective
2. **TTFB is the real bottleneck** - TCP connect is fast; waiting for upstream response is slow
3. **Connection pileup causes cascade failures** - Too many concurrent handshakes overwhelm upstream
4. **System recovers quickly** - Once load stops, system returns to normal within seconds
