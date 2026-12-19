//! Runs a flowgraph on a background thread with the real loader, so the
//! UI stays responsive and the result is exactly what `aether` would do.

use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::thread;
use std::time::{Duration, Instant};

use aether::BlockReport;
use aether::spec::{self, FlowgraphSpec};

/// How a run ended.
#[derive(Debug, Clone)]
pub enum RunOutcome {
    Finished {
        elapsed: Duration,
        /// Each block's [`aether::Block::report`], by dotted id.
        reports: Vec<(String, BlockReport)>,
    },
    /// The spec didn't load (the loader's error message).
    Failed(String),
}

/// A run in progress.
pub struct Run {
    started: Instant,
    rx: Receiver<RunOutcome>,
}

impl Run {
    /// Starts building and running `spec`. If `working_dir` is given,
    /// relative paths in the spec are resolved against it.
    pub fn start(spec: FlowgraphSpec, working_dir: Option<std::path::PathBuf>) -> Self {
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            let spec = match working_dir {
                Some(dir) => resolve_paths(spec, &dir),
                None => spec,
            };
            let started = Instant::now();
            let outcome = match spec::build(spec) {
                Ok(mut loaded) => {
                    loaded.run();
                    RunOutcome::Finished {
                        elapsed: started.elapsed(),
                        reports: loaded.reports(),
                    }
                }
                Err(e) => RunOutcome::Failed(e.to_string()),
            };
            let _ = tx.send(outcome);
        });
        Self {
            started: Instant::now(),
            rx,
        }
    }

    pub fn elapsed(&self) -> Duration {
        self.started.elapsed()
    }

    /// The outcome, once the run has ended.
    pub fn poll(&self) -> Option<RunOutcome> {
        match self.rx.try_recv() {
            Ok(outcome) => Some(outcome),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(RunOutcome::Failed(
                "the flowgraph panicked while running (see the terminal for details)".to_string(),
            )),
        }
    }
}

/// Makes every relative `path`-kind param absolute against `dir`, so a
/// spec run from the GUI finds the same files as one run from its own
/// directory. Which params are paths comes from the catalog.
pub fn resolve_paths(mut spec: FlowgraphSpec, dir: &std::path::Path) -> FlowgraphSpec {
    use aether::catalog::{self, ParamKind};
    use aether::spec::{ParamValue, ScopeSpec};

    fn walk(scope: &mut ScopeSpec, dir: &std::path::Path) {
        for block in &mut scope.blocks {
            let Some(d) = catalog::find(&block.kind) else {
                continue;
            };
            for p in d.params().iter().filter(|p| p.kind() == ParamKind::Path) {
                if let Some(text) = block.params.scalar(p.name())
                    && !text.starts_with('$')
                    && std::path::Path::new(text).is_relative()
                {
                    let abs = dir.join(text).to_string_lossy().into_owned();
                    block.params.set(p.name(), ParamValue::Scalar(abs));
                }
            }
        }
        for child in &mut scope.scopes {
            walk(child, dir);
        }
    }
    walk(&mut spec.scope, dir);
    spec
}
