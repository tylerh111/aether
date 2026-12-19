//! Demonstrates converting between aether's three file formats with
//! [`aether::io`]'s conversion functions, starting from the raw binary
//! file `generate_binary.py` produces.
//!
//! ```text
//! python3 crates/aether/examples/generate_binary.py
//! cargo run --example convert_formats_example
//! ```

use aether::io;

fn main() {
    let bin_path = concat!(env!("CARGO_MANIFEST_DIR"), "/examples/data/samples.bin");
    let csv_path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/examples/data/samples_from_bin.csv"
    );
    let aether_path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/examples/data/samples_from_csv.dat"
    );

    if let Err(e) = io::binary_to_csv::<f32>(bin_path, csv_path) {
        eprintln!("failed to convert {bin_path}: {e}");
        eprintln!("(run `python3 crates/aether/examples/generate_binary.py` first)");
        std::process::exit(1);
    }
    println!("{bin_path} -> {csv_path}:");
    print!("{}", std::fs::read_to_string(csv_path).unwrap());

    io::csv_to_aether::<f32>(csv_path, aether_path).unwrap();
    let roundtrip = io::aether_format::read::<f32>(aether_path).unwrap();
    println!("{csv_path} -> {aether_path}, read back: {roundtrip:?}");
}
