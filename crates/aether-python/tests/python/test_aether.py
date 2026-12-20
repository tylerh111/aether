"""Tests for the aether Python bindings. Run by `cargo test -p aether-python`."""

import json
import tempfile
import unittest
from pathlib import Path

import aether
from aether import Block, Collect, IterSource, Map, WorkStatus

SPECS = Path(__file__).resolve().parents[3] / "aether" / "examples" / "specs"


def tone(fg, name="tone", n=20):
    return fg.add(
        "signal_source", name, frequency_hz=5.0, sample_rate_hz=100.0, amplitude=1.0, num_samples=n
    )


class Doubler(Block):
    inputs = ["f32"]
    outputs = ["f32"]

    def work(self, ports):
        items = ports.pop_all()
        for x in items:
            ports.push(x * 2)
        if ports.inputs_done():
            ports.close()
            return WorkStatus.DONE
        return WorkStatus.OK if items else WorkStatus.IDLE


class CatalogBlocks(unittest.TestCase):
    def test_catalog_lists_every_kind(self):
        cat = aether.catalog()
        self.assertEqual(cat["version"], aether.version())
        self.assertIn("scale", aether.kinds())
        self.assertEqual(len(cat["blocks"]), len(aether.kinds()))

    def test_builtin_pipeline(self):
        fg = aether.Flowgraph()
        fg.add("vector_source_f32", "src", items_f32=[1.0, 2.0, 3.0])
        fg.add("scale", "gain", gain=0.5)
        fg.add("vector_sink_f32", "dst")
        fg.connect("src", "gain")
        fg.connect("gain", "dst")
        fg.run()
        self.assertEqual(fg.report("dst"), aether.Report("3 items", [0.5, 1.0, 1.5]))
        self.assertIsNone(fg.report("gain"))

    def test_default_names_are_unique(self):
        fg = aether.Flowgraph()
        self.assertEqual(fg.add("scale", gain=1), "scale")
        self.assertEqual(fg.add("scale", gain=2), "scale_2")
        self.assertEqual(fg.blocks, ["scale", "scale_2"])
        self.assertIn("scale_2", fg)
        self.assertEqual(len(fg), 2)

    def test_params_accept_python_values(self):
        fg = aether.Flowgraph()
        fg.add("vector_source_i32", "src", items_i32=(4, 5))
        fg.add("moving_average", "avg", window=2)  # int for a usize param
        fg.add("scale", "gain", gain=1e-1)  # float repr "0.1"
        self.assertEqual(len(fg), 3)

    def test_bad_blocks_raise_aether_error(self):
        fg = aether.Flowgraph()
        with self.assertRaisesRegex(aether.AetherError, "unknown type 'nope'"):
            fg.add("nope")
        with self.assertRaisesRegex(aether.AetherError, "unknown param 'gian'"):
            fg.add("scale", gian=0.5)
        with self.assertRaisesRegex(aether.AetherError, "missing required param 'gain'"):
            fg.add("scale")
        with self.assertRaisesRegex(aether.AetherError, "invalid"):
            fg.add("scale", gain="loud")
        fg.add("scale", "x", gain=1)
        with self.assertRaisesRegex(ValueError, "already exists"):
            fg.add("scale", "x", gain=1)

    def test_connections_are_checked(self):
        fg = aether.Flowgraph()
        fg.add("vector_source_i32", "ints", items_i32=[1])
        fg.add("vector_sink_f32", "floats")
        with self.assertRaisesRegex(aether.AetherError, "type mismatch"):
            fg.connect("ints", "floats")
        with self.assertRaisesRegex(ValueError, "no output 1"):
            fg.connect("ints", "floats", src_port=1)
        with self.assertRaisesRegex(KeyError, "no block named 'ghost'"):
            fg.connect("ghost", "floats")

    def test_ports_describe_types(self):
        fg = aether.Flowgraph()
        fg.add("threshold", "t", threshold=0.5)
        self.assertEqual(
            fg.ports("t"),
            {"inputs": ["f32"], "outputs": ["f32"], "message_inputs": [], "message_outputs": ["String"]},
        )


class PythonBlocks(unittest.TestCase):
    def test_python_transform_between_rust_blocks(self):
        fg = aether.Flowgraph()
        fg.add("vector_source_f32", "src", items_f32=[1, 2, 3])
        fg.add(Doubler("double"))
        fg.add("vector_sink_f32", "dst")
        fg.connect("src", "double")
        fg.connect("double", "dst")
        fg.run()
        self.assertEqual(fg.report("dst").series, [2.0, 4.0, 6.0])

    def test_helpers(self):
        fg = aether.Flowgraph()
        src = IterSource("src", range(5), "i32", batch=2)
        sq = Map("sq", lambda x: x * x, "i32")
        text = Map("text", str, "i32", "string")
        out = Collect("out", "string")
        for b in (src, sq, text, out):
            fg.add(b)
        fg.connect(src, sq)
        fg.connect(sq, text)
        fg.connect(text, out)
        fg.run()
        self.assertEqual(out.items, ["0", "1", "4", "9", "16"])
        self.assertEqual(fg.report(out).summary, "5 items")

    def test_every_item_type_round_trips(self):
        values = {
            "f32": [0.5, -2.0],
            "i32": [1, -7],
            "f64": [0.1, 1e300],
            "bool": [True, False],
            "string": ["a", "ü"],
            "bytes": [b"\x00\xff", b""],
            "object": [{"k": 1}, None, [1, 2]],
        }
        self.assertEqual(sorted(values), sorted(aether.ITEM_TYPES))
        for ty, items in values.items():
            with self.subTest(ty=ty):
                fg = aether.Flowgraph()
                out = Collect("out", ty)
                fg.add(IterSource("src", items, ty))
                fg.add(out)
                fg.connect("src", out)
                fg.run()
                self.assertEqual(out.items, items)

    def test_wrong_value_type_raises_from_run(self):
        fg = aether.Flowgraph()
        fg.add(IterSource("src", ["not a number"], "f32"))
        fg.add("vector_sink_f32", "dst")
        fg.connect("src", "dst")
        with self.assertRaisesRegex(TypeError, "f32 port can't carry a Python str") as ctx:
            fg.run()
        self.assertIn("raised in work() of block 'src'", ctx.exception.__notes__)
        # The failed source closed its output, so the sink still finished.
        self.assertEqual(fg.report("dst").summary, "0 items")

    def test_exceptions_propagate_with_a_note(self):
        class Boom(Block):
            outputs = ["f32"]

            def work(self, ports):
                raise RuntimeError("boom")

        fg = aether.Flowgraph()
        fg.add(Boom("b"))
        with self.assertRaisesRegex(RuntimeError, "boom"):
            fg.run()

    def test_work_must_return_a_status(self):
        class Lazy(Block):
            def work(self, ports):
                return None

        fg = aether.Flowgraph()
        fg.add(Lazy())
        with self.assertRaisesRegex(TypeError, "must return an aether.WorkStatus"):
            fg.run()

    def test_block_declarations_are_validated(self):
        fg = aether.Flowgraph()

        class BadType(Block):
            inputs = ["f16"]

            def work(self, ports):
                return WorkStatus.DONE

        with self.assertRaisesRegex(ValueError, "unknown item type 'f16'"):
            fg.add(BadType())
        with self.assertRaisesRegex(TypeError, "needs a work"):
            fg.add(type("NoWork", (), {"name": "x"})())
        with self.assertRaisesRegex(TypeError, "keyword params only apply"):
            fg.add(Doubler(), gain=1)

    def test_duck_typed_blocks_work(self):
        class Plain:
            name = "plain"
            inputs = ["i32"]

            def __init__(self):
                self.seen = []

            def work(self, ports):
                self.seen += ports.pop_all()
                return WorkStatus.DONE if ports.inputs_done() else WorkStatus.IDLE

        fg = aether.Flowgraph()
        fg.add("vector_source_i32", "src", items_i32=[3, 4])
        plain = Plain()
        fg.add(plain)
        fg.connect("src", "plain")
        fg.run()
        self.assertEqual(plain.seen, [3, 4])

    def test_object_ports_only_join_object_ports(self):
        fg = aether.Flowgraph()
        fg.add(IterSource("objs", [object()], "object"))
        fg.add("vector_sink_f32", "dst")
        with self.assertRaisesRegex(aether.AetherError, "type mismatch"):
            fg.connect("objs", "dst")

    def test_ports_raise_index_errors(self):
        class Peek(Block):
            def work(self, ports):
                ports.pop(3)

        fg = aether.Flowgraph()
        fg.add(Peek())
        with self.assertRaisesRegex(IndexError, "no input 3"):
            fg.run()


class Messages(unittest.TestCase):
    def test_python_block_receives_rust_messages(self):
        class Alerts(Block):
            message_inputs = ["string"]

            def __init__(self):
                super().__init__("alerts")
                self.got = []

            def work(self, ports):
                return WorkStatus.DONE

            def handle_messages(self, ports):
                self.got += ports.recv_all()

        fg = aether.Flowgraph()
        tone(fg)
        fg.add("threshold", "watch", threshold=0.9)
        alerts = Alerts()
        fg.add(alerts)
        fg.connect("tone", "watch")
        fg.connect_message("watch", alerts)
        fg.run()
        self.assertTrue(alerts.got)
        self.assertTrue(all("exceeded threshold" in m for m in alerts.got))

    def test_python_block_sends_to_rust_message_log(self):
        class Announcer(Block):
            message_outputs = ["string"]

            def work(self, ports):
                ports.send("hello from python")
                return WorkStatus.DONE

        fg = aether.Flowgraph()
        fg.add(Announcer("say"))
        fg.add("message_log", "log")
        fg.connect_message("say", "log")
        fg.run()
        self.assertEqual(fg.report("log").summary, "1 message, last: hello from python")

    def test_unhandled_messages_are_dropped_not_spun_on(self):
        class Deaf(Block):
            message_inputs = ["f64"]

            def work(self, ports):
                return WorkStatus.DONE

        class Talker(Block):
            message_outputs = ["f64"]

            def work(self, ports):
                ports.send(1.0)
                return WorkStatus.DONE

        fg = aether.Flowgraph()
        fg.add(Talker("t"))
        fg.add(Deaf("d"))
        fg.connect_message("t", "d")
        fg.run()  # finishes instead of looping forever

    def test_message_buffer_caps_python_inboxes(self):
        class Burst(Block):
            message_outputs = ["i32"]

            def work(self, ports):
                for i in range(5):
                    ports.send(i)
                return WorkStatus.DONE

        class Last(Block):
            message_inputs = ["i32"]
            message_buffer = 2

            def __init__(self):
                super().__init__("last")
                self.got = []

            def work(self, ports):
                return WorkStatus.DONE

            def handle_messages(self, ports):
                self.got += ports.recv_all()

        fg = aether.Flowgraph()
        last = Last()
        fg.add(Burst("burst"))
        fg.add(last)
        fg.connect_message("burst", last)
        fg.run()
        self.assertEqual(last.got, [3, 4])


class Specs(unittest.TestCase):
    def test_load_spec_file_and_extend_it(self):
        fg = aether.Flowgraph.from_spec_file(SPECS / "scoped_pipeline.json")
        self.assertIn("stage2.mul", fg.blocks)
        self.assertEqual(fg.variables["stage2.factor"], 10.0)
        out = Collect("tap", "f32")
        fg.add(out)
        fg.connect("stage2.mul", out)
        fg.run()
        self.assertEqual(out.items, [20.0, 40.0, 60.0])
        self.assertEqual(fg.report("dst").series, [20.0, 40.0, 60.0])

    def test_every_example_spec_loads(self):
        for path in SPECS.iterdir():
            with self.subTest(spec=path.name):
                aether.Flowgraph.from_spec_file(path)

    def test_spec_text_in_each_format(self):
        text = (SPECS / "signal_pipeline.toml").read_text()
        fg = aether.Flowgraph.from_spec(text, "toml")
        fg.run()
        self.assertEqual(fg.report("capture").summary, "20 items")
        with self.assertRaisesRegex(ValueError, "unknown spec format"):
            aether.Flowgraph.from_spec(text, "yaml")
        with self.assertRaises(aether.AetherError):
            aether.Flowgraph.from_spec("{}", "json")

    def test_file_blocks_use_paths(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "out.csv"
            fg = aether.Flowgraph()
            fg.add(IterSource("src", [1.5, 2.5]))
            fg.add("csv_file_sink_f32", "csv", path=path)
            fg.connect("src", "csv")
            fg.run()
            del fg  # closes the file
            self.assertEqual(path.read_text().split(), ["value", "1.5", "2.5"])


PICK_SOURCE = """{
  "version": "0.0.0", "name": "pick", "scope": { "id": "global",
    "variables": [
      { "id": "use_b", "type": "bool", "value": "false" },
      { "id": "gain", "type": "f32", "value": "1.0", "live": true }
    ],
    "blocks": [
      { "id": "a", "type": "vector_source_f32", "params": { "items_f32": [1.0] }, "enabled": "!$use_b" },
      { "id": "b", "type": "vector_source_f32", "params": { "items_f32": [2.0] }, "enabled": "$use_b" },
      { "id": "amp", "type": "scale", "params": { "gain": "$gain" } },
      { "id": "dst", "type": "vector_sink_f32" }
    ],
    "connections": [
      { "from_block": "a", "to_block": "amp" },
      { "from_block": "b", "to_block": "amp" },
      { "from_block": "amp", "to_block": "dst" }
    ] } }"""


class Counter(Block):
    """Emits 1.0, 2.0, ... one per round, calling hook(n) after each."""

    outputs = ["f32"]

    def __init__(self, limit=None, hook=None):
        super().__init__("count")
        self.n = 0.0
        self.limit = limit
        self.hook = hook or (lambda n: None)

    def work(self, ports):
        if self.limit is not None and self.n >= self.limit:
            ports.close()
            return WorkStatus.DONE
        self.n += 1
        ports.push(self.n)
        self.hook(self.n)
        return WorkStatus.OK


class Tunable(Block):
    """Adds `offset` to every sample; `offset` can change while running."""

    inputs = ["f32"]
    outputs = ["f32"]

    def __init__(self):
        super().__init__("offset")
        self.offset = 0.0

    def set_param(self, name, value):
        if name != "offset":
            raise KeyError(name)
        if value < 0:
            raise ValueError("offset must not be negative")
        self.offset = value

    def work(self, ports):
        items = ports.pop_all()
        for x in items:
            ports.push(x + self.offset)
        if ports.inputs_done():
            ports.close()
            return WorkStatus.DONE
        return WorkStatus.OK if items else WorkStatus.IDLE


class LiveControl(unittest.TestCase):
    def test_load_time_variables(self):
        fg = aether.Flowgraph.from_spec(PICK_SOURCE, variables={"use_b": True, "gain": 3.0})
        self.assertNotIn("a", fg)
        fg.run()
        self.assertEqual(fg.report("dst").series, [6.0])
        with self.assertRaisesRegex(aether.AetherError, "declares no such variable"):
            aether.Flowgraph.from_spec(PICK_SOURCE, variables={"nope": 1})

    def test_load_time_variables_from_a_file(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "pick.json"
            path.write_text(PICK_SOURCE)
            fg = aether.Flowgraph.from_spec_file(path, variables={"use_b": True})
            self.assertIn("b", fg)

    def test_live_spec_variable(self):
        fg = aether.Flowgraph.from_spec(PICK_SOURCE)
        fg.set_variable("gain", 4)
        self.assertEqual(fg.variable("gain"), 4.0)
        self.assertEqual(fg.variables["gain"], 4.0)
        self.assertEqual(fg.variables["use_b"], False)
        with self.assertRaises(KeyError):
            fg.set_variable("use_b", True)  # not live
        with self.assertRaisesRegex(aether.AetherError, "expected a f32"):
            fg.set_variable("gain", True)
        fg.run()
        self.assertEqual(fg.report("dst").series, [4.0])

    def test_targets(self):
        fg = aether.Flowgraph.from_spec(PICK_SOURCE)
        fg.set("gain", 3)
        self.assertEqual(fg.value("gain"), 3.0)
        self.assertEqual(fg.value("amp:gain"), 3.0)
        self.assertEqual(fg.param("amp", "gain"), 3.0)
        self.assertEqual(fg.value("use_b"), False)  # resolved at load time
        with self.assertRaisesRegex(aether.AetherError, "set the variable instead"):
            fg.set("amp:gain", 1.0)
        with self.assertRaises(ValueError):
            fg.set("amp:", 1.0)
        with self.assertRaises(KeyError):
            fg.value("nope")
        handle = fg.handle()
        handle.set("gain", 2)
        self.assertEqual(handle.value("gain"), 2.0)
        self.assertEqual(handle.value("amp:gain"), 3.0)  # queued, not applied
        fg.run()
        self.assertEqual(handle.value("amp:gain"), 2.0)
        self.assertEqual(handle.param("amp", "gain"), 2.0)
        self.assertEqual(fg.report("dst").series, [2.0])

    def test_setter_block(self):
        fg = aether.Flowgraph()
        fg.add("scale", "amp", gain=1.0)
        fg.add("setter", "set", target="amp:gain", value="4")
        self.assertEqual(fg.param("amp", "gain"), 1.0)
        fg.add_variable("volume", 1.0)
        fg.add("setter", "set_volume", target="volume")
        fg.add_variable("ceiling", 1.0, writers=["external"])
        with self.assertRaisesRegex(aether.AetherError, "its writers are: external"):
            fg.add("setter", "set_ceiling", target="ceiling")

    def test_subscribe(self):
        fg = aether.Flowgraph()
        fg.add(IterSource("src", [1.0, 2.0]))
        fg.add("scale", "amp", gain=1.0)
        out = Collect("out")
        fg.add(out)
        fg.connect("src", "amp")
        fg.connect("amp", "out")
        fg.add_variable("volume", 1.0)
        handle = fg.handle()
        heard = []
        handle.subscribe("amp:gain", lambda target, value: heard.append((target, value)))
        # A callback can make changes of its own, through a handle.
        handle.subscribe("volume", lambda _, value: handle.set("amp:gain", value * 3))
        handle.set("volume", 2.0)
        fg.run()
        self.assertEqual(heard, [("amp:gain", 6.0)])
        self.assertEqual(out.items, [6.0, 12.0])

        def broken(target, value):
            raise RuntimeError("no thanks")
        sub = handle.subscribe("amp:gain", broken)
        fg.set("amp:gain", 1.0)
        errors = fg.take_control_errors()
        self.assertEqual(len(errors), 1)
        self.assertIn("a hook on 'amp:gain' failed", errors[0])
        self.assertIn("no thanks", errors[0])
        self.assertTrue(handle.unsubscribe(sub))
        self.assertFalse(handle.unsubscribe(sub))
        with self.assertRaises(KeyError):
            handle.subscribe("nope", print)

    def test_variable_writers_and_limits(self):
        fg = aether.Flowgraph()
        fg.add_variable("level", 0.5, at_least=0, at_most=1)
        with self.assertRaisesRegex(aether.AetherError, "more than the maximum, 1"):
            fg.set("level", 2)
        with self.assertRaisesRegex(aether.AetherError, "less than the minimum, 0"):
            fg.add_variable("low", -1.0, at_least=0)
        fg.add_variable("mode", "slow", one_of=["slow", "fast"])
        with self.assertRaisesRegex(aether.AetherError, "not one of: slow, fast"):
            fg.set("mode", "medium")
        fg.add_variable("graph_only", 1.0, writers=["graph"])
        with self.assertRaisesRegex(aether.AetherError, "can't be set by external"):
            fg.set("graph_only", 2.0)
        with self.assertRaisesRegex(aether.AetherError, "can't be set by external"):
            fg.handle().set("graph_only", 2.0)
        with self.assertRaises(ValueError):
            fg.add_variable("bad", 1.0, writers=["owner"])
        with self.assertRaises(ValueError):
            fg.add_variable("bad", 1.0, writers=["code"])

    def test_list_and_usize_values(self):
        spec = json.dumps({
            "version": aether.version(),
            "name": "lists",
            "scope": {
                "id": "global",
                "variables": [
                    {"id": "items", "type": "f32_list", "value": "1.0"},
                    {"id": "window", "type": "usize", "value": "1", "live": True},
                ],
                "blocks": [
                    {"id": "src", "type": "vector_source_f32", "params": {"items_f32": "$items"}},
                    {"id": "avg", "type": "moving_average", "params": {"window": "$window"}},
                    {"id": "dst", "type": "vector_sink_f32"},
                ],
                "connections": [
                    {"from_block": "src", "to_block": "avg"},
                    {"from_block": "avg", "to_block": "dst"},
                ],
            },
        })
        fg = aether.Flowgraph.from_spec(spec, variables={"items": [2, 4.0, 6]})
        self.assertEqual(fg.variables["items"], [2.0, 4.0, 6.0])
        self.assertEqual(fg.variable("window"), 1)
        fg.set_variable("window", 2)
        with self.assertRaisesRegex(aether.AetherError, "less than the minimum, 1"):
            fg.set_variable("window", 0)
        fg.run()
        self.assertEqual(fg.report("dst").series, [2.0, 3.0, 5.0])

        fg = aether.Flowgraph()
        fg.add_variable("sizes", (1, 2))
        self.assertEqual(fg.variable("sizes"), [1, 2])
        fg.add_variable("count", 3, type="usize")
        self.assertEqual(fg.variable("count"), 3)
        fg.add_variable("where", Path("a.csv"))
        self.assertEqual(fg.variable("where"), "a.csv")
        with self.assertRaises(ValueError):
            fg.add_variable("bad", -1, type="usize")
        with self.assertRaises(TypeError):
            fg.add_variable("bad", [True])

    def test_set_param_on_catalog_blocks(self):
        fg = aether.Flowgraph()
        fg.add(IterSource("src", [1.0, 2.0]))
        fg.add("scale", "amp", gain=1.0)
        out = fg.add(Collect("out"))
        fg.connect("src", "amp")
        fg.connect("amp", out)
        fg.set_param("amp", "gain", 5)
        with self.assertRaises(KeyError):
            fg.set_param("nope", "gain", 1.0)
        with self.assertRaisesRegex(aether.AetherError, "can change while it runs"):
            fg.set_param("amp", "volume", 1.0)
        with self.assertRaisesRegex(aether.AetherError, "not a valid f32"):
            fg.set_param("amp", "gain", "loud")
        with self.assertRaisesRegex(aether.AetherError, "not the f32_list"):
            fg.set_param("amp", "gain", [1.0])
        with self.assertRaises(TypeError):
            fg.set_param("amp", "gain", {"a": 1})
        fg.run()
        self.assertEqual(fg.report(out).series, [5.0, 10.0])

    def test_python_blocks_can_have_live_params(self):
        fg = aether.Flowgraph()
        fg.add(Counter(limit=4, hook=lambda n: n == 2 and handle.set_param("offset", "offset", 10)))
        handle = fg.handle()
        fg.add(Tunable())
        out = fg.add(Collect("out"))
        fg.connect("count", "offset")
        fg.connect("offset", out)
        fg.set_param("offset", "offset", 0.5)
        with self.assertRaisesRegex(aether.AetherError, "can change while it runs"):
            fg.set_param("offset", "scale", 1)
        with self.assertRaisesRegex(aether.AetherError, "must not be negative"):
            fg.set_param("offset", "offset", -1)
        fg.run()
        # The change made after item 2 applies from the next round on.
        self.assertEqual(fg.report(out).series, [1.5, 2.5, 13.0, 14.0])

    def test_refused_queued_changes_are_reported_after_the_run(self):
        fg = aether.Flowgraph()
        fg.add(Counter(limit=1))
        fg.add(Tunable())
        fg.connect("count", "offset")
        fg.handle().set_param("offset", "offset", -5)
        fg.run()
        errors = fg.take_control_errors()
        self.assertEqual(len(errors), 1)
        self.assertIn("must not be negative", errors[0])

    def test_live_variables_in_code(self):
        fg = aether.Flowgraph()
        fg.add(IterSource("src", [1.0]))
        fg.add("scale", "left", gain=1.0)
        fg.add("scale", "right", gain=1.0)
        fg.connect("src", "left")
        fg.connect("left", "right")
        out = fg.add(Collect("out"))
        fg.connect("right", out)
        fg.add_variable("volume", 2.0)
        fg.bind_variable("volume", "left", "gain")
        fg.bind_variable("volume", "right", "gain")
        fg.handle().set_variable("volume", 3.0)
        self.assertEqual(fg.handle().variables(), {"volume": 3.0})
        self.assertEqual(fg.variables, {"volume": 3.0})
        fg.run()
        self.assertEqual(fg.report(out).series, [9.0])

    def test_another_thread_can_stop_a_run(self):
        import threading
        import time

        fg = aether.Flowgraph()
        fg.add("signal_source", "tone", frequency_hz=5.0, sample_rate_hz=100.0, amplitude=1.0,
               num_samples=2**62)
        fg.add("vector_sink_f32", "dst")
        fg.connect("tone", "dst")
        handle = fg.handle()

        def stop_soon():
            time.sleep(0.05)
            handle.stop()

        stopper = threading.Thread(target=stop_soon)
        stopper.start()
        fg.run()  # only returns because the GIL is released while it runs
        stopper.join()
        self.assertTrue(fg.report("dst").summary.endswith("items"))

    def test_select_and_param_setter_from_python(self):
        fg = aether.Flowgraph()
        tone(fg, n=10)
        fg.add("threshold", "watch", threshold=0.9)
        fg.add("scale", "gain", gain=1.0)
        fg.add("param_setter", "mute", block="gain", param="gain", value="0")
        out = fg.add(Collect("out"))
        fg.connect("tone", "watch")
        fg.connect("watch", "gain")
        fg.connect("gain", out)
        fg.connect_message("watch", "mute")
        fg.run()
        # The setter runs on the control plane's thread, so when the mute
        # lands varies; that it lands before the run ends doesn't.
        self.assertEqual(len(fg.report(out).series), 10)
        self.assertEqual(fg.param("gain", "gain"), 0.0)

        # On the data plane, messages arrive in the same rounds as data:
        # muted from the sample after the peak.
        fg = aether.Flowgraph()
        fg.override_channel("messages", plane="data")
        self.assertEqual(fg.channel_overrides, [("messages", ["plane"])])
        tone(fg, n=10)
        fg.add("threshold", "watch", threshold=0.9)
        fg.add("scale", "gain", gain=1.0)
        fg.add("param_setter", "mute", block="gain", param="gain", value="0")
        out = fg.add(Collect("out"))
        fg.connect("tone", "watch")
        fg.connect("watch", "gain")
        fg.connect("gain", out)
        fg.connect_message("watch", "mute")
        fg.run()
        series = fg.report(out).series
        self.assertTrue(all(x > 0 for x in series[1:5]), series)
        self.assertEqual(series[5:], [0.0] * 5)

        fg = aether.Flowgraph()
        fg.add(IterSource("a", [1.0]))
        fg.add(IterSource("b", [2.0]))
        fg.add("select_f32", "pick", active=1)
        out = fg.add(Collect("out"))
        fg.connect("a", "pick")
        fg.connect("b", "pick", dst_port=1)
        fg.connect("pick", out)
        fg.run()
        self.assertEqual(fg.report(out).series, [2.0])

    def test_edit_the_graph(self):
        fg = aether.Flowgraph()
        fg.add(IterSource("src", [1.0, 2.0]))
        out = Collect("out")
        fg.add(out)
        fg.connect("src", "out")
        self.assertEqual(fg.connections, [("src", 0, "out", 0)])

        edit = fg.edit()
        edit.add("scale", "amp", gain=10)
        edit.disconnect("src", "out")
        edit.connect("src", "amp")
        edit.connect("amp", "out")
        self.assertEqual(len(edit), 4)
        fg.apply(edit)
        with self.assertRaisesRegex(ValueError, "already applied"):
            fg.apply(edit)
        self.assertEqual(fg.connections, [("src", 0, "amp", 0), ("amp", 0, "out", 0)])
        fg.run()
        self.assertEqual(out.items, [10.0, 20.0])

        # A failed edit changes nothing.
        edit = fg.edit()
        edit.add("scale", "extra", gain=2)
        edit.connect("extra", "nope")
        with self.assertRaisesRegex(aether.AetherError, "no block named 'nope'"):
            fg.apply(edit)
        self.assertNotIn("extra", fg)

        # A replacement keeps the name and connections.
        fg.replace("amp", "scale", gain=100)
        self.assertEqual(fg.param("amp", "gain"), 100.0)
        fg.replace("amp", Map("amp", lambda x: x + 1))
        with self.assertRaisesRegex(aether.AetherError, "can't replace block 'amp'"):
            fg.replace("amp", "vector_sink_f32")

        # Removing the source leaves the rest waiting for a new one.
        fg.remove("src")
        self.assertEqual(fg.blocks, ["out", "amp"])
        fg.add(IterSource("more", [5.0]))
        fg.connect("more", "amp")
        fg.run()
        self.assertEqual(out.items, [10.0, 20.0, 6.0])
        self.assertTrue(fg.is_done("out"))

    def test_handle_edits_while_running(self):
        import threading

        fg = aether.Flowgraph()
        out = Collect("out")
        fg.add(out)
        handle = fg.handle()
        swaps = []

        def refill(block):
            swaps.append(block)
            if len(swaps) < 3:
                handle.replace(block, "vector_source_f32", items_f32=[float(len(swaps) + 1)])
            else:
                handle.stop()

        def build():
            edit = handle.edit()
            edit.add("vector_source_f32", "src", items_f32=[1.0])
            edit.connect("src", "out")
            handle.apply(edit)
            handle.on_finished("src", refill)

        # The edit names "src" as soon as it's added, so on_finished can
        # find it before the edit is applied.
        build_thread = threading.Thread(target=build)
        build_thread.start()
        build_thread.join()
        fg.run_until_stopped()
        self.assertEqual(out.items, [1.0, 2.0, 3.0])
        self.assertEqual(swaps, ["src"] * 3)
        handle.connect("src", "nope")
        fg.run()
        self.assertEqual(len(fg.take_control_errors()), 1)


class GuideExamples(unittest.TestCase):
    """Every ```python block in docs/python/guide.md and the README runs."""

    def test_guide_examples_run(self):
        import contextlib
        import io
        import os

        root = Path(__file__).resolve().parents[4]
        blocks = []
        for doc in (root / "docs" / "python" / "guide.md", root / "README.md"):
            text = doc.read_text()
            blocks += [b.split("```", 1)[0] for b in text.split("```python\n")[1:]]
        self.assertGreater(len(blocks), 6)
        cwd = os.getcwd()
        os.chdir(root)
        try:
            for i, code in enumerate(blocks, 1):
                with self.subTest(block=i), contextlib.redirect_stdout(io.StringIO()):
                    exec(compile(code, f"docs block {i}", "exec"), {})
        finally:
            os.chdir(cwd)


class Stubs(unittest.TestCase):
    def test_stub_names_exist(self):
        import ast

        stub = Path(aether.__file__).with_name("_aether.pyi")
        tree = ast.parse(stub.read_text())
        native = __import__("aether._aether", fromlist=["*"])
        for node in tree.body:
            if isinstance(node, (ast.ClassDef, ast.FunctionDef)) and not node.name.startswith("_"):
                self.assertTrue(hasattr(native, node.name), node.name)
                if isinstance(node, ast.ClassDef):
                    for member in node.body:
                        if isinstance(member, ast.FunctionDef) and not member.name.startswith("__"):
                            cls = getattr(native, node.name)
                            self.assertTrue(hasattr(cls, member.name), f"{node.name}.{member.name}")


if __name__ == "__main__":
    unittest.main()


class Routing(unittest.TestCase):
    def graph(self):
        fg = aether.Flowgraph()
        fg.add(IterSource("src", [0.5, 2.0, 3.0]))
        fg.add("threshold", "watch", threshold=1.0)
        fg.add("threshold", "quiet", threshold=2.5)
        fg.connect("src", "watch")
        fg.connect("src", "quiet")
        return fg

    def count(self, fg, name):
        return fg.report(name).summary.split(",")[0]

    def test_listen_with_filters(self):
        fg = self.graph()
        fg.add("message_log", "all")
        fg.add("message_log", "some")
        fg.add("message_log", "none")
        fg.listen("all", "everything")
        fg.listen("some", [{"from": ["watch"]}], port=0)
        fg.listen("none", {"not": "everything"})
        self.assertEqual(len(fg.message_connections), 3)
        self.assertEqual(fg.route_warnings(), [
            "listener 'none:listen0' hears nothing: its filters match no emitter "
            "of alloc::string::String on channel 'messages'"
        ])
        fg.run()
        self.assertEqual(self.count(fg, "all"), "3 messages")
        self.assertEqual(self.count(fg, "some"), "2 messages")
        fg.unlisten("all")
        self.assertEqual(len(fg.message_connections), 1)

    def test_bad_filters_and_overrides(self):
        fg = self.graph()
        fg.add("message_log", "log")
        with self.assertRaisesRegex(ValueError, "no filter named 'nope'"):
            fg.listen("log", "nope")
        with self.assertRaisesRegex(ValueError, "unknown field `form`"):
            fg.listen("log", {"form": ["watch"]})
        with self.assertRaisesRegex(ValueError, "no loss policy named 'leaky'"):
            fg.override_channel("messages", loss="leaky")
        with self.assertRaisesRegex(ValueError, "no channel named 'nope'"):
            fg.override_channel("nope", plane="data")
        fg.override_channel(
            "errors", loss={"kind": "drop_oldest", "params": {"capacity": 4}}, unrouted="drop"
        )
        self.assertEqual(fg.channel_overrides, [("errors", ["loss", "unrouted"])])

    def test_errors_reach_an_error_log(self):
        fg = aether.Flowgraph()
        fg.add("error_log", "errors", quiet=True)
        fg.listen("errors", "flowgraph")
        # A queued change that fails when the run applies it.
        fg.handle().remove("ghost")
        fg.run()
        summary = fg.report("errors").summary
        self.assertTrue(summary.startswith("1 error, last: flowgraph: "), summary)
        self.assertIn("ghost", summary)
