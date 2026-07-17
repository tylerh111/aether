# Changelog

All notable changes to Aether are recorded here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/). Aether has not
had a tagged release yet, so everything sits under Unreleased.

## [Unreleased]
### Added

- Core dataflow engine modeled on GNU Radio: the `Block` trait, `WorkStatus` (`Ok` / `Idle` / `Done`), typed `Port` queues, and a cooperative, insertion-order `Flowgraph` scheduler with `add`, `connect`, `run`, and typed `get` / `get_mut` lookups.
- Sample blocks: `VectorSource`, `SignalSource` (sine tone), `Map`, `Scale`, `MovingAverage`, `VectorSink`, `PrintSink`.
- Examples `vector_pipeline` and `signal_pipeline`.
