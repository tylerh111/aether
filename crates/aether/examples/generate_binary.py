#!/usr/bin/env python3
"""Generates examples/data/samples.bin: a small raw binary file of
little-endian f32 samples, with no header -- the same layout
aether::io::binary (and aether::blocks::BinaryFileSource) expects.

Demonstrates that the raw binary format needs no aether-specific tooling
to produce: any language that can pack little-endian floats can write
one.

    python3 crates/aether/examples/generate_binary.py
    cargo run -p aether --example binary_file_example
"""

import pathlib
import struct

SAMPLES = [0.0, 1.0, -1.0, 2.5, -2.5, 3.14159, -3.14159, 42.0]

def main() -> None:
    out_dir = pathlib.Path(__file__).parent / "data"
    out_dir.mkdir(exist_ok=True)
    out_path = out_dir / "samples.bin"

    with open(out_path, "wb") as f:
        for sample in SAMPLES:
            f.write(struct.pack("<f", sample))  # little-endian f32

    print(f"wrote {len(SAMPLES)} f32 samples ({out_path.stat().st_size} bytes) to {out_path}")


if __name__ == "__main__":
    main()
