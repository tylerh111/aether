"""Builds a pipeline from built-in Rust blocks and a Python block, runs it,
and prints the results.

    cargo build -p aether-python      # or: maturin develop
    python crates/aether-python/examples/pipeline.py
"""

import aether
from aether import Block, Collect, WorkStatus


class Rectify(Block):
    """A Python transform: replaces each sample with its absolute value and
    sends a message every time the sign flips."""

    inputs = ["f32"]
    outputs = ["f32"]
    message_outputs = ["string"]

    def __init__(self, name: str) -> None:
        super().__init__(name)
        self.last_sign = 0
        self.index = 0

    def work(self, ports: aether.Ports) -> WorkStatus:
        samples = ports.pop_all()
        for x in samples:
            sign = (x > 0) - (x < 0)
            if sign and self.last_sign and sign != self.last_sign:
                ports.send(f"sign flipped at sample {self.index}")
            self.last_sign = sign or self.last_sign
            ports.push(abs(x))
            self.index += 1
        if ports.inputs_done():
            ports.close()
            return WorkStatus.DONE
        return WorkStatus.OK if samples else WorkStatus.IDLE


fg = aether.Flowgraph()
fg.add("signal_source", "tone", frequency_hz=5.0, sample_rate_hz=100.0, amplitude=1.0, num_samples=40)
fg.add(Rectify("rectify"))
fg.add("moving_average", "smooth", window=4)
out = Collect("out", "f32")
fg.add(out)
fg.add("message_log", "log")  # a Rust block that prints each message

fg.connect("tone", "rectify")
fg.connect("rectify", "smooth")
fg.connect("smooth", out)
fg.connect_message("rectify", "log")
fg.run()

print("smoothed:", [round(x, 3) for x in out.items[:8]], "...")
for name, report in fg.reports():
    print(f"{name}: {report.summary}")
