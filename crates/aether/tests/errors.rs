//! The `errors` channel ([`aether::channel::ERRORS`]): blocks report
//! errors, the flowgraph reports its own, and an error nobody hears goes
//! to the channel's unrouted policy.

use std::any::Any;
use std::sync::{Arc, Mutex};

use aether::blocks::{ErrorLog, Scale};
use aether::channel::{self, Override, Unheard, Unrouted};
use aether::control::ControlError;
use aether::filter::Filter;
use aether::{Block, Emitter, ErrorReport, Flowgraph, InputPort, OutputPort, WorkStatus};

/// Reports each of its `faults` once, from `work`.
struct Faulty {
    name: String,
    errors: Emitter,
    faults: Vec<&'static str>,
}

impl Faulty {
    fn new(name: &str, faults: &[&'static str]) -> Self {
        Faulty {
            name: name.into(),
            errors: Emitter::errors(),
            faults: faults.to_vec(),
        }
    }
}

impl Block for Faulty {
    fn name(&self) -> &str {
        &self.name
    }
    fn num_inputs(&self) -> usize {
        0
    }
    fn num_outputs(&self) -> usize {
        0
    }
    fn input(&self, idx: usize) -> &InputPort {
        panic!("no input {idx}")
    }
    fn output(&self, idx: usize) -> &OutputPort {
        panic!("no output {idx}")
    }
    fn num_emitters(&self) -> usize {
        1
    }
    fn emitter(&self, idx: usize) -> &Emitter {
        assert_eq!(idx, 0);
        &self.errors
    }
    fn work(&mut self) -> WorkStatus {
        if self.faults.is_empty() {
            return WorkStatus::Done;
        }
        self.errors.report(self.faults.remove(0));
        WorkStatus::Ok
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

/// Records what nobody heard.
#[derive(Debug, Default, Clone)]
struct Record(Arc<Mutex<Vec<String>>>);

impl Unrouted for Record {
    fn name(&self) -> &str {
        "record"
    }
    fn unheard(&self, item: &Unheard) {
        self.0.lock().unwrap().push(channel::policy::describe(item));
    }
}

impl Record {
    fn take(&self) -> Vec<String> {
        std::mem::take(&mut self.0.lock().unwrap())
    }
}

fn reports(fg: &Flowgraph, log: aether::BlockId) -> Vec<String> {
    fg.get::<ErrorLog>(log)
        .unwrap()
        .reports()
        .iter()
        .map(ToString::to_string)
        .collect()
}

#[test]
fn the_core_defines_an_errors_channel() {
    let errors = channel::find(channel::ERRORS).unwrap();
    assert_eq!(errors.flow(), channel::Flow::Indirect);
    assert_eq!(errors.plane_name(), channel::CONTROL_PLANE);
    assert_eq!(errors.loss_policy().name(), "lossless");
    assert_eq!(errors.unrouted_policy().name(), "log");
    assert!(channel::is_builtin(channel::ERRORS));
    let messages = channel::find(channel::MESSAGES).unwrap();
    assert_eq!(messages.unrouted_policy().name(), "drop");
    assert_eq!(channel::policy::unrouted_names(), ["drop", "log"]);
}

#[test]
fn an_error_log_hears_what_blocks_report() {
    let mut fg = Flowgraph::new();
    fg.add(Faulty::new("faulty", &["disk full", "disk still full"]));
    let log = fg.add(ErrorLog::new("log").quiet());
    fg.listen(log, 0, [Filter::from(["faulty"])]).unwrap();
    fg.run();
    assert_eq!(
        reports(&fg, log),
        ["faulty: disk full", "faulty: disk still full"]
    );
    let summary = fg.block(log).report().unwrap().summary;
    assert_eq!(summary, "2 errors, last: faulty: disk still full");
}

#[test]
fn errors_nobody_hears_go_to_the_unrouted_policy() {
    let record = Record::default();
    let mut fg = Flowgraph::new();
    fg.override_channel(channel::ERRORS, Override::new().unrouted(record.clone()))
        .unwrap();
    fg.add(Faulty::new("faulty", &["lost"]));
    fg.run();
    assert_eq!(record.take(), ["unheard on channel 'errors': faulty: lost"]);

    // Heard errors don't reach it.
    let mut fg = Flowgraph::new();
    fg.override_channel(channel::ERRORS, Override::new().unrouted(record.clone()))
        .unwrap();
    fg.add(Faulty::new("faulty", &["found"]));
    let log = fg.add(ErrorLog::new("log").quiet());
    fg.listen(log, 0, [Filter::everything()]).unwrap();
    fg.run();
    assert!(record.take().is_empty());
    assert_eq!(reports(&fg, log), ["faulty: found"]);
}

#[test]
fn a_payload_filter_that_admits_nothing_leaves_errors_unheard() {
    let record = Record::default();
    let mut fg = Flowgraph::new();
    fg.override_channel(channel::ERRORS, Override::new().unrouted(record.clone()))
        .unwrap();
    fg.add(Faulty::new("faulty", &["keep", "skip"]));
    let log = fg.add(ErrorLog::new("log").quiet());
    let only_keep = Filter::payload(|e| {
        e.downcast_ref::<ErrorReport>()
            .is_some_and(|r| r.message == "keep")
    });
    fg.listen(log, 0, [only_keep]).unwrap();
    fg.run();
    assert_eq!(reports(&fg, log), ["faulty: keep"]);
    assert_eq!(record.take(), ["unheard on channel 'errors': faulty: skip"]);
}

#[test]
fn the_flowgraph_reports_failed_queued_changes() {
    let mut fg = Flowgraph::new();
    fg.add(Scale::new("amp", 1.0));
    fg.add(Faulty::new("faulty", &["from a block"]));
    let own = fg.add(ErrorLog::new("own").quiet());
    let blocks = fg.add(ErrorLog::new("blocks").quiet());
    fg.listen(own, 0, [Filter::Flowgraph]).unwrap();
    fg.listen(blocks, 0, [Filter::from(["faulty"])]).unwrap();
    fg.handle().set_param("amp", "gain", "loud").unwrap();
    fg.handle()
        .report_error(ControlError::UnknownBlock("ghost".into()));
    fg.run();
    let heard = reports(&fg, own);
    assert_eq!(heard.len(), 2, "{heard:?}");
    // `report_error` records at once; the param change fails when the
    // run applies it.
    assert_eq!(heard[0], "flowgraph: no block named 'ghost'");
    assert!(
        heard[1].starts_with("flowgraph: block 'amp' param 'gain'"),
        "{heard:?}"
    );
    assert_eq!(reports(&fg, blocks), ["faulty: from a block"]);
    // They're still kept for take_control_errors.
    assert_eq!(fg.take_control_errors().len(), 2);
    assert!(fg.route_warnings().is_empty());
}

#[test]
fn everything_hears_blocks_and_the_flowgraph() {
    let mut fg = Flowgraph::new();
    fg.add(Faulty::new("faulty", &["one"]));
    let log = fg.add(ErrorLog::new("log").quiet());
    fg.listen(log, 0, [Filter::everything()]).unwrap();
    fg.handle()
        .report_error(ControlError::UnknownBlock("ghost".into()));
    fg.run();
    let heard = reports(&fg, log);
    assert_eq!(heard.len(), 2, "{heard:?}");
    assert!(heard.contains(&"faulty: one".to_string()), "{heard:?}");
}

#[test]
fn messages_can_be_logged_when_unheard_too() {
    let record = Record::default();
    let mut fg = Flowgraph::new();
    fg.override_channel(channel::MESSAGES, Override::new().unrouted(record.clone()))
        .unwrap();
    let src = fg.add(aether::blocks::VectorSource::new("src", vec![2.0_f32]));
    let watch = fg.add(aether::blocks::Threshold::new("watch", 1.0));
    fg.connect(src, 0, watch, 0).unwrap();
    fg.run();
    assert_eq!(
        record.take(),
        ["nobody hears alloc::string::String from 'watch' on channel 'messages'"]
    );
}

#[test]
fn specs_listen_for_errors() {
    let loaded = aether::spec::from_json(
        r#"{ "version": "0.0.0", "name": "errs", "scope": { "id": "global",
          "blocks": [{ "id": "log", "type": "error_log", "params": { "quiet": true } }],
          "listen": [{ "block": "log", "filters": ["flowgraph"] }] } }"#,
    )
    .unwrap();
    let mut fg = loaded.flowgraph;
    let log = fg.find("log").unwrap();
    fg.handle()
        .report_error(ControlError::UnknownBlock("ghost".into()));
    fg.run();
    assert_eq!(reports(&fg, log).len(), 1);
}
