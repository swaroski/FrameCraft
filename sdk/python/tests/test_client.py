import os
import tempfile
import unittest

from framecraft import FrameCraft, FrameCraftError, film, layer, scene


class Client(unittest.TestCase):
    def test_write_look_render(self):
        with tempfile.TemporaryDirectory() as d, FrameCraft.local(d, bin=os.environ.get("VIDEO", "video")) as fc:
            fc.new_project("a")
            fc.write_project("a", content=film("Hi", [scene("one", layer("text", "t", text="Hello", size=60, enter={"preset": "fade"}), duration=1)], output={"width": 320, "height": 180, "fps": 24}))
            self.assertTrue(fc.frame("a", 0.6, 160).startswith(b"\x89PNG"))
            seen = []
            r = fc.render("a", on_progress=seen.append)
            self.assertEqual(r["frames"], 24)
            with self.assertRaisesRegex(FrameCraftError, "unknown list"):
                fc.catalog(kind="nope")
            with self.assertRaises(FrameCraftError):
                fc.render("missing")


if __name__ == "__main__":
    unittest.main()
