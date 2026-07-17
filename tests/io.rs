//! Integration tests for [`aether::io`] and the file-backed source/sink
//! blocks built on it, exercised entirely through the public API.

use std::path::{Path, PathBuf};

use aether::Flowgraph;
use aether::blocks::{
    AetherFileSink, AetherFileSource, BinaryFileSink, BinaryFileSource, CsvFileSink, CsvFileSource,
    VectorSink, VectorSource,
};
use aether::io::{self, Format, IoFormatError};

/// A path in the OS temp dir unique to this test process + name, so
/// concurrent test runs never collide.
fn temp_path(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("aether_io_test_{}_{name}", std::process::id()))
}

fn cleanup(path: &Path) {
    std::fs::remove_file(path).ok();
}

// --- io::binary ----------------------------------------------------------

#[test]
fn binary_round_trip() {
    let path = temp_path("binary_round_trip.bin");
    let items = vec![1.0f32, -2.5, 0.0, 3.75];
    io::binary::write(&path, &items).unwrap();
    assert_eq!(io::binary::read::<f32>(&path).unwrap(), items);
    cleanup(&path);
}

#[test]
fn binary_round_trip_i32() {
    let path = temp_path("binary_round_trip_i32.bin");
    let items = vec![1i32, -2, 0, 42];
    io::binary::write(&path, &items).unwrap();
    assert_eq!(io::binary::read::<i32>(&path).unwrap(), items);
    cleanup(&path);
}

#[test]
fn binary_truncated_file_is_reported() {
    let path = temp_path("binary_truncated.bin");
    std::fs::write(&path, [0u8; 6]).unwrap(); // not a multiple of 4
    let err = io::binary::read::<f32>(&path).unwrap_err();
    assert!(matches!(err, IoFormatError::TruncatedRecord { .. }));
    cleanup(&path);
}

// --- io::csv ---------------------------------------------------------------

#[test]
fn csv_round_trip_skips_header() {
    let path = temp_path("round_trip.csv");
    let items = vec![1.5f32, -2.0, 3.0];
    io::csv::write(&path, &items).unwrap();

    let contents = std::fs::read_to_string(&path).unwrap();
    assert!(contents.starts_with("value\n"));

    assert_eq!(io::csv::read::<f32>(&path).unwrap(), items);
    cleanup(&path);
}

#[test]
fn csv_invalid_field_is_reported() {
    let path = temp_path("invalid.csv");
    std::fs::write(&path, "value\n1.0\nnot_a_number\n3.0\n").unwrap();
    let err = io::csv::read::<f32>(&path).unwrap_err();
    assert!(matches!(
        err,
        IoFormatError::InvalidCsvField { line: 3, .. }
    ));
    cleanup(&path);
}

#[test]
fn csv_without_header_still_reads_first_row() {
    let path = temp_path("no_header.csv");
    std::fs::write(&path, "1.0\n2.0\n3.0\n").unwrap();
    assert_eq!(io::csv::read::<f32>(&path).unwrap(), vec![1.0, 2.0, 3.0]);
    cleanup(&path);
}

// --- io::aether_format -----------------------------------------------------

#[test]
fn aether_format_round_trip() {
    let path = temp_path("round_trip.aether");
    let items = vec![10.0f32, 20.0, 30.0];
    io::aether_format::write(&path, &items).unwrap();
    assert_eq!(io::aether_format::read::<f32>(&path).unwrap(), items);
    cleanup(&path);
}

#[test]
fn aether_format_rejects_bad_magic() {
    let path = temp_path("bad_magic.aether");
    std::fs::write(&path, [0u8; 10]).unwrap();
    let err = io::aether_format::read::<f32>(&path).unwrap_err();
    assert!(matches!(err, IoFormatError::BadMagic { .. }));
    cleanup(&path);
}

#[test]
fn aether_format_rejects_type_mismatch() {
    let path = temp_path("type_mismatch.aether");
    io::aether_format::write(&path, &[1.0f32, 2.0]).unwrap();
    let err = io::aether_format::read::<i32>(&path).unwrap_err();
    assert!(matches!(err, IoFormatError::TypeMismatch { .. }));
    cleanup(&path);
}

#[test]
fn aether_format_rejects_unsupported_version() {
    let path = temp_path("bad_version.aether");
    let mut bytes = io::aether_format::MAGIC.to_vec();
    bytes.push(io::aether_format::VERSION + 1);
    bytes.push(<f32 as io::WireFormat>::TAG);
    std::fs::write(&path, bytes).unwrap();
    let err = io::aether_format::read::<f32>(&path).unwrap_err();
    assert!(matches!(err, IoFormatError::UnsupportedVersion { .. }));
    cleanup(&path);
}

// --- io::convert -------------------------------------------------------

#[test]
fn convert_round_trips_through_every_format() {
    let bin = temp_path("convert.bin");
    let csv = temp_path("convert.csv");
    let aether = temp_path("convert.aether");
    let back = temp_path("convert_back.bin");

    let items = vec![1.0f32, 2.5, -3.0];
    io::binary::write(&bin, &items).unwrap();

    io::binary_to_csv::<f32>(&bin, &csv).unwrap();
    assert_eq!(io::csv::read::<f32>(&csv).unwrap(), items);

    io::csv_to_aether::<f32>(&csv, &aether).unwrap();
    assert_eq!(io::aether_format::read::<f32>(&aether).unwrap(), items);

    io::aether_to_csv::<f32>(&aether, &csv).unwrap();
    io::csv_to_binary::<f32>(&csv, &back).unwrap();
    assert_eq!(io::binary::read::<f32>(&back).unwrap(), items);

    io::convert::<f32>(Format::Binary, &bin, Format::Aether, &aether).unwrap();
    assert_eq!(io::aether_format::read::<f32>(&aether).unwrap(), items);

    for p in [&bin, &csv, &aether, &back] {
        cleanup(p);
    }
}

// --- File-backed blocks --------------------------------------------------

#[test]
fn binary_file_source_and_sink_round_trip_through_flowgraph() {
    let input = temp_path("block_src.bin");
    let output = temp_path("block_dst.bin");
    io::binary::write(&input, &[1.0f32, 2.0, 3.0]).unwrap();

    let mut fg = Flowgraph::new();
    let source = fg.add(BinaryFileSource::<f32>::new("src", &input).unwrap());
    let sink = fg.add(BinaryFileSink::<f32>::new("dst", &output).unwrap());
    fg.connect(source, 0, sink, 0).unwrap();
    fg.run();

    assert_eq!(
        io::binary::read::<f32>(&output).unwrap(),
        vec![1.0, 2.0, 3.0]
    );
    cleanup(&input);
    cleanup(&output);
}

#[test]
fn csv_file_source_and_sink_round_trip_through_flowgraph() {
    let path = temp_path("block.csv");

    let mut fg = Flowgraph::new();
    let source = fg.add(VectorSource::new("src", vec![1.0f32, 2.0, 3.0]));
    let sink = fg.add(CsvFileSink::<f32>::new("dst", &path).unwrap());
    fg.connect(source, 0, sink, 0).unwrap();
    fg.run();

    let mut fg = Flowgraph::new();
    let source = fg.add(CsvFileSource::<f32>::new("src", &path).unwrap());
    let sink = fg.add(VectorSink::<f32>::new("dst"));
    fg.connect(source, 0, sink, 0).unwrap();
    fg.run();

    assert_eq!(
        fg.get::<VectorSink<f32>>(sink).unwrap().data(),
        &[1.0, 2.0, 3.0]
    );
    cleanup(&path);
}

#[test]
fn aether_file_source_and_sink_round_trip_through_flowgraph() {
    let path = temp_path("block.aether");

    let mut fg = Flowgraph::new();
    let source = fg.add(VectorSource::new("src", vec![5.0f32, 6.0, 7.0]));
    let sink = fg.add(AetherFileSink::<f32>::new("dst", &path).unwrap());
    fg.connect(source, 0, sink, 0).unwrap();
    fg.run();

    let mut fg = Flowgraph::new();
    let source = fg.add(AetherFileSource::<f32>::new("src", &path).unwrap());
    let sink = fg.add(VectorSink::<f32>::new("dst"));
    fg.connect(source, 0, sink, 0).unwrap();
    fg.run();

    assert_eq!(
        fg.get::<VectorSink<f32>>(sink).unwrap().data(),
        &[5.0, 6.0, 7.0]
    );

    match AetherFileSource::<i32>::new("wrong_type", &path) {
        Err(IoFormatError::TypeMismatch { .. }) => {}
        Err(e) => panic!("expected TypeMismatch, got {e}"),
        Ok(_) => panic!("expected reading as i32 to fail"),
    }

    cleanup(&path);
}
